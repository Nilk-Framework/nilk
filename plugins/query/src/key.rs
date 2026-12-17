//! Query keys.

use std::fmt;
use std::hash::{Hash, Hasher};

use serde::Serialize;
use serde_json::Value;

/// What identifies a query in the cache: any [`Serialize`] value, such as
/// a string, a tuple or a struct.
///
/// A sequence (a tuple, array or `Vec`) is a key of several parts; any
/// other value is a key of one part, so `"notes"` and `["notes"]` are the
/// same key. Parts are compared by value, objects regardless of the order
/// of their fields.
///
/// Filters match keys by prefix ([`starts_with`](Self::starts_with)):
/// `["notes"]` matches `("notes", 1)` and `("notes", "archived")`.
#[derive(Clone)]
pub struct QueryKey {
    parts: Vec<Value>,
    /// The parts as canonical JSON (object fields sorted): the identity.
    hash: String,
}

impl QueryKey {
    /// The key for `key`.
    ///
    /// # Panics
    ///
    /// If `key` can't be serialised to JSON (a map whose keys aren't
    /// strings, for example).
    pub fn new(key: impl Serialize) -> QueryKey {
        let value = serde_json::to_value(key)
            .unwrap_or_else(|e| panic!("a query key must serialise to JSON: {e}"));
        let parts = match value {
            Value::Array(parts) => parts,
            other => vec![other],
        };
        let mut hash = String::new();
        canonical(&Value::Array(parts.clone()), &mut hash);
        QueryKey { parts, hash }
    }

    /// The parts of the key.
    pub fn parts(&self) -> &[Value] {
        &self.parts
    }

    /// Whether `prefix` matches the start of this key. A part that is an
    /// object matches when each of its fields matches, so a filter can
    /// name only some fields.
    pub fn starts_with(&self, prefix: &QueryKey) -> bool {
        prefix.parts.len() <= self.parts.len()
            && prefix
                .parts
                .iter()
                .zip(&self.parts)
                .all(|(p, k)| partial_match(p, k))
    }
}

fn partial_match(filter: &Value, key: &Value) -> bool {
    match (filter, key) {
        (Value::Object(f), Value::Object(k)) => f
            .iter()
            .all(|(name, fv)| k.get(name).is_some_and(|kv| partial_match(fv, kv))),
        _ => filter == key,
    }
}

/// JSON with object fields sorted, whatever map type serde_json was built
/// with.
fn canonical(value: &Value, out: &mut String) {
    match value {
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(item, out);
            }
            out.push(']');
        }
        Value::Object(fields) => {
            let mut fields: Vec<_> = fields.iter().collect();
            fields.sort_by(|a, b| a.0.cmp(b.0));
            out.push('{');
            for (i, (name, item)) in fields.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(name.clone()).to_string());
                out.push(':');
                canonical(item, out);
            }
            out.push('}');
        }
        scalar => out.push_str(&scalar.to_string()),
    }
}

impl PartialEq for QueryKey {
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash
    }
}

impl Eq for QueryKey {}

impl Hash for QueryKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.hash.hash(state);
    }
}

impl fmt::Display for QueryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.hash)
    }
}

impl fmt::Debug for QueryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "QueryKey({})", self.hash)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn scalars_and_one_part_sequences_are_the_same_key() {
        assert_eq!(QueryKey::new("notes"), QueryKey::new(["notes"]));
        assert_eq!(QueryKey::new(("notes",)), QueryKey::new(vec!["notes"]));
        assert_ne!(QueryKey::new(("notes", 1)), QueryKey::new(("notes", 2)));
        assert_ne!(QueryKey::new(("notes", 1)), QueryKey::new(("notes", "1")));
    }

    #[test]
    fn object_field_order_does_not_matter() {
        let a = QueryKey::new(("notes", json!({ "page": 1, "sort": "new" })));
        let b = QueryKey::new(("notes", json!({ "sort": "new", "page": 1 })));
        assert_eq!(a, b);
        assert_eq!(a.to_string(), r#"["notes",{"page":1,"sort":"new"}]"#);
    }

    #[test]
    fn prefixes_match_parts_and_object_subsets() {
        let key = QueryKey::new(("notes", json!({ "page": 1, "sort": "new" })));
        assert!(key.starts_with(&QueryKey::new("notes")));
        assert!(key.starts_with(&key));
        assert!(key.starts_with(&QueryKey::new(("notes", json!({ "sort": "new" })))));
        assert!(!key.starts_with(&QueryKey::new(("notes", json!({ "sort": "old" })))));
        assert!(!key.starts_with(&QueryKey::new("todos")));
        assert!(!QueryKey::new("notes").starts_with(&key));
        assert!(key.starts_with(&QueryKey::new(Vec::<u8>::new())));
    }
}
