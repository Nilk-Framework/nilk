//! Nilk documentation pages, embedded at compile time and served as MCP resources.
//!
//! Each page is stored as the raw MDX source from `site/src/docs/`, copied
//! into this crate's `docs/` so that it is in the published package (a test
//! keeps the copies in step with the site). Before
//! returning to a client we strip the MDX-specific bits (import lines and JSX
//! component blocks) so the client sees clean Markdown.

/// A documentation page: its MCP slug and embedded MDX source.
pub struct DocPage {
    /// The URI path segment used in `nilk://docs/{slug}`.
    pub slug: &'static str,
    /// A short human-readable title.
    pub title: &'static str,
    /// The raw MDX source.
    pub mdx: &'static str,
    /// Its file, relative to `docs/` here and to `site/src/docs/`. Read by
    /// the test that keeps the copies in step.
    #[cfg_attr(not(test), allow(dead_code))]
    pub path: &'static str,
}

macro_rules! doc {
    ($slug:literal, $title:literal, $path:literal) => {
        DocPage {
            slug: $slug,
            title: $title,
            mdx: include_str!(concat!("../docs/", $path)),
            path: $path,
        }
    };
}

/// Every documentation page, in navigation order.
pub static DOCS: &[DocPage] = &[
    // Getting started
    doc!("", "Introduction", "index.mdx"),
    doc!("install", "Install", "install.mdx"),
    doc!("first-app", "Your first app", "first-app.mdx"),
    doc!("cli", "CLI reference", "cli.mdx"),
    // Building UI
    doc!("syntaxes", "Three ways to write UI", "syntaxes.mdx"),
    doc!("components", "Components", "components.mdx"),
    doc!("state", "State and hooks", "state.mdx"),
    doc!("layout", "Layout", "layout.mdx"),
    doc!("widgets", "Widgets", "widgets.mdx"),
    doc!("styling", "Styling", "styling.mdx"),
    // Apps
    doc!("navigation", "Navigation", "navigation.mdx"),
    doc!("async", "Async and tasks", "async.mdx"),
    doc!("lifecycle", "Lifecycle", "lifecycle.mdx"),
    doc!("hot-reload", "Hot reload", "hot-reload.mdx"),
    doc!("testing", "Testing", "testing.mdx"),
    // Plugins
    doc!("plugins", "Using plugins", "plugins.mdx"),
    doc!("plugins/writing", "Writing a plugin", "plugins/writing.mdx"),
    doc!("plugins/storage", "Plugin: Storage", "plugins/storage.mdx"),
    doc!(
        "plugins/secure-storage",
        "Plugin: Secure storage",
        "plugins/secure-storage.mdx"
    ),
    doc!(
        "plugins/local-auth",
        "Plugin: Local auth",
        "plugins/local-auth.mdx"
    ),
    doc!(
        "plugins/date-picker",
        "Plugin: Date picker",
        "plugins/date-picker.mdx"
    ),
    doc!(
        "plugins/calendar",
        "Plugin: Calendar",
        "plugins/calendar.mdx"
    ),
    doc!("plugins/http", "Plugin: HTTP", "plugins/http.mdx"),
    doc!("plugins/query", "Plugin: Queries", "plugins/query.mdx"),
    doc!("plugins/network", "Plugin: Network", "plugins/network.mdx"),
    doc!("plugins/crypto", "Plugin: Crypto", "plugins/crypto.mdx"),
    doc!(
        "plugins/permissions",
        "Plugin: Permissions",
        "plugins/permissions.mdx"
    ),
    doc!(
        "plugins/image-picker",
        "Plugin: Image picker",
        "plugins/image-picker.mdx"
    ),
    doc!(
        "plugins/notifications",
        "Plugin: Notifications",
        "plugins/notifications.mdx"
    ),
    doc!(
        "plugins/device-info",
        "Plugin: Device info",
        "plugins/device-info.mdx"
    ),
    doc!(
        "plugins/clipboard",
        "Plugin: Clipboard",
        "plugins/clipboard.mdx"
    ),
    doc!("plugins/haptics", "Plugin: Haptics", "plugins/haptics.mdx"),
    doc!(
        "plugins/url-launcher",
        "Plugin: URL launcher",
        "plugins/url-launcher.mdx"
    ),
    doc!("plugins/share", "Plugin: Share", "plugins/share.mdx"),
    doc!("web3", "Web3", "web3.mdx"),
    doc!(
        "plugins/web3-widgets",
        "Plugin: Web3 widgets",
        "plugins/web3-widgets.mdx"
    ),
    // Guides
    doc!("from-flutter", "Coming from Flutter", "from-flutter.mdx"),
    doc!(
        "from-react-native",
        "Coming from React Native",
        "from-react-native.mdx"
    ),
    doc!("platforms", "Platforms", "platforms.mdx"),
    doc!("architecture", "Architecture", "architecture.mdx"),
];

/// Return the page for `slug`, if it exists.
pub fn get(slug: &str) -> Option<&'static DocPage> {
    DOCS.iter().find(|p| p.slug == slug)
}

/// Return the stripped Markdown for `slug`, or `None` if unknown.
pub fn markdown(slug: &str) -> Option<String> {
    get(slug).map(|p| strip_mdx(p.mdx))
}

/// Strip MDX-specific syntax from a page, leaving clean Markdown.
///
/// Removes:
/// - `import …` lines at the top of the file
/// - Self-closing JSX component blocks (`<Name … />`) including multi-line ones
/// - Opening/closing JSX tags for known wrapper components
pub fn strip_mdx(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut skip_blank = false;

    // Work line by line so import detection is straightforward.
    for line in src.lines() {
        let trimmed = line.trim();

        // Skip import lines
        if trimmed.starts_with("import ") {
            skip_blank = true;
            continue;
        }

        // Skip JSX component opening lines (components start with uppercase)
        // These look like `<ComponentName` or `<ComponentName ...>`
        if trimmed.starts_with('<')
            && trimmed
                .chars()
                .nth(1)
                .map(|c| c.is_uppercase())
                .unwrap_or(false)
        {
            skip_blank = true;
            continue;
        }

        // Skip JSX closing tags `</ComponentName>`
        if trimmed.starts_with("</")
            && trimmed
                .chars()
                .nth(2)
                .map(|c| c.is_uppercase())
                .unwrap_or(false)
        {
            skip_blank = true;
            continue;
        }

        // Skip JSX self-closing end `/>` lines (continuation of a component block)
        if trimmed == "/>" || trimmed.ends_with("/>") && !trimmed.starts_with("//") {
            skip_blank = true;
            continue;
        }

        // Skip JSX prop lines (lines of the form `propName={...}` or `propName="..."`)
        // These appear inside a multi-line JSX component block.
        if !trimmed.is_empty()
            && !trimmed.starts_with('#')
            && !trimmed.starts_with('-')
            && !trimmed.starts_with('*')
            && !trimmed.starts_with('`')
            && !trimmed.starts_with('>')
            && is_jsx_prop_line(trimmed)
        {
            skip_blank = true;
            continue;
        }

        // Collapse multiple blank lines produced by the removal above.
        if trimmed.is_empty() && skip_blank {
            continue;
        }
        skip_blank = false;

        out.push_str(line);
        out.push('\n');
    }

    // Trim leading/trailing blank lines.
    out.trim().to_string()
}

/// Returns true if `line` looks like a JSX prop inside a component block:
/// `identifier={...}` or `identifier="..."` or just an expression like `{...}`.
fn is_jsx_prop_line(line: &str) -> bool {
    // Pattern: word chars, then `=`, then `{` or `"`
    let mut it = line.chars();
    let mut has_ident = false;
    while let Some(c) = it.next() {
        if c.is_alphanumeric() || c == '_' || c == '-' {
            has_ident = true;
        } else if c == '=' && has_ident {
            return matches!(it.next(), Some('{') | Some('"') | Some('`'));
        } else {
            break;
        }
    }
    // Also match raw `{...}` expressions on their own line
    line.starts_with('{') && line.ends_with('}')
}

/// Search all doc pages for `query` (case-insensitive).
/// Returns up to `limit` matches as (slug, title, excerpt) triples.
pub fn search(query: &str, limit: usize) -> Vec<(&'static str, &'static str, String)> {
    let query_lower = query.to_lowercase();
    let mut results = Vec::new();
    for page in DOCS {
        if results.len() >= limit {
            break;
        }
        let content = strip_mdx(page.mdx);
        let content_lower = content.to_lowercase();
        if let Some(pos) = content_lower.find(&query_lower) {
            let start = content[..pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
            let end = content[pos..]
                .find('\n')
                .map(|i| pos + i)
                .unwrap_or(content.len())
                .min(pos + 200);
            let excerpt = content[start..end].trim().to_string();
            results.push((page.slug, page.title, excerpt));
        }
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_slugs_resolve() {
        for page in DOCS {
            assert!(
                !page.mdx.is_empty(),
                "docs page {:?} has empty content",
                page.slug
            );
        }
    }

    #[test]
    fn strip_removes_imports() {
        let src = "import { Foo } from \"./Foo\";\n\n# Title\n\nBody text.\n";
        let stripped = strip_mdx(src);
        assert!(
            !stripped.contains("import"),
            "import not removed: {stripped}"
        );
        assert!(stripped.contains("# Title"));
        assert!(stripped.contains("Body text."));
    }

    #[test]
    fn strip_removes_jsx_components() {
        let src = "# Title\n\n<Styles\n  label=\"x\"\n  builders={`code`}\n/>\n\nBody.\n";
        let stripped = strip_mdx(src);
        assert!(!stripped.contains("<Styles"), "JSX not removed: {stripped}");
        assert!(stripped.contains("# Title"));
        assert!(stripped.contains("Body."));
    }

    #[test]
    fn search_finds_match() {
        let results = search("counter", 5);
        assert!(
            !results.is_empty(),
            "expected at least one hit for 'counter'"
        );
    }

    #[test]
    fn get_returns_page() {
        assert!(get("first-app").is_some());
        assert!(get("nonexistent-slug").is_none());
    }
}

#[cfg(test)]
mod sync_tests {
    use super::DOCS;
    use std::path::Path;

    /// The copies in `docs/` match the site's pages. Skipped outside the
    /// repository (in the published package there is no site).
    #[test]
    fn docs_match_the_site() {
        let site = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../site/src/docs");
        if !site.exists() {
            return;
        }
        let stale: Vec<&str> = DOCS
            .iter()
            .filter(|d| std::fs::read_to_string(site.join(d.path)).ok().as_deref() != Some(d.mdx))
            .map(|d| d.path)
            .collect();
        assert!(
            stale.is_empty(),
            "crates/cargo-nilk/docs is out of date for {stale:?}; from the repository root run:\n\
             for f in {}; do cp site/src/docs/$f crates/cargo-nilk/docs/$f; done",
            stale.join(" ")
        );
    }
}
