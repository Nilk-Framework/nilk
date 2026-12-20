//! The hot-reload patch format: what `cargo nilk` sends to a running app
//! when a `ui!` / `rsx!` block changes, and what the runtime applies.
//!
//! A *block* is the body of a `ui!` / `rsx!` invocation, or the body of a
//! closure written in widget syntax inside one (`item_builder: |i|
//! Text(..)`). It is identified by its [`Site`]: where its first token was
//! when the app was compiled.
//!
//! A patch describes the new block in terms of the old one. Everything that
//! is Rust code (expressions, closures, `if` conditions, `for` loops) must
//! come from the compiled block: it is referred to by its index in a
//! pre-order walk of the old block. Literals (strings, numbers, booleans),
//! values made of Nilk's style types (`Colors::RED`,
//! `TextStyle::new().font_size(20)`, see [`Expr`]) and the widget structure
//! are data.
//!
//! A `StyleSheet!` is a block too: one root call per entry, named
//! `sheet::entry`, whose named arguments are the entry's properties.

use serde::{Deserialize, Serialize};

/// The version of this format. An app built with another one answers
/// [`Reply::Failed`] (and `cargo nilk` rebuilds it).
pub const PROTOCOL: u32 = 2;

/// Sent to the app; replaces every patch it holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Message {
    /// [`PROTOCOL`] of the sender (absent before version 2).
    #[serde(default)]
    pub version: u32,
    pub patches: Vec<BlockPatch>,
}

impl Message {
    pub fn new(patches: Vec<BlockPatch>) -> Message {
        Message {
            version: PROTOCOL,
            patches,
        }
    }
}

impl Default for Message {
    /// No patches: every block runs its compiled code.
    fn default() -> Message {
        Message::new(Vec::new())
    }
}

/// Sent back by the app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Reply {
    /// The patches were applied and rendered.
    Applied,
    /// A patch could not be applied; the app needs a rebuild.
    Failed(String),
}

/// Where a block's first token was in the compiled source.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Site {
    /// As the compiler saw it (often relative to the workspace root);
    /// patches carry the absolute path, and match by suffix.
    pub file: String,
    /// 1-based.
    pub line: u32,
    /// 0-based, in characters.
    pub column: u32,
}

impl Site {
    /// Whether `self` (from a patch, absolute) and `compiled` (from the
    /// compiler) are the same place: same line and column, and one path
    /// ends with the other, component-wise.
    pub fn matches(&self, compiled: &Site) -> bool {
        if self.line != compiled.line || self.column != compiled.column {
            return false;
        }
        let parts = |p: &str| -> Vec<String> {
            p.split(['/', '\\'])
                .filter(|s| !s.is_empty() && *s != ".")
                .map(str::to_string)
                .collect()
        };
        let (a, b) = (parts(&self.file), parts(&compiled.file));
        let n = a.len().min(b.len());
        n > 0 && a[a.len() - n..] == b[b.len() - n..]
    }
}

/// The new contents of one block.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlockPatch {
    pub site: Site,
    pub roots: Vec<Node>,
}

/// An item of a block or of a children list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Node {
    Call(Call),
    /// The compiled `{expr}` item with this index.
    Expr(u32),
    /// The compiled `if` with this index; `then` / `otherwise` may only use
    /// what the compiled branch had.
    If {
        index: u32,
        then: Vec<Node>,
        otherwise: Vec<Node>,
    },
    /// The compiled `for` with this index; `body` is built once per item.
    For {
        index: u32,
        body: Vec<Node>,
    },
}

/// A widget call.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Call {
    /// The compiled call this is (keeping its Rust expressions), or `None`
    /// for a new built-in widget made only of literals (see [`BUILTINS`]).
    pub origin: Option<u32>,
    /// As written: `Text`, `Image::network`, `nilk::Column`.
    pub name: String,
    /// One per positional argument: the value for a literal, `None` for a
    /// compiled expression.
    pub positional: Vec<Option<Lit>>,
    pub named: Vec<(String, Arg)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Arg {
    /// A literal argument the compiled call also had: its (maybe new) value.
    Lit(Lit),
    /// A literal argument the compiled call did not have: set at runtime,
    /// for the setters in [`BUILTINS`].
    NewLit(Lit),
    /// `children: [..]` (`many`), or a single child (`child: X`, or an
    /// `rsx!` child list given to a single-child widget).
    Widgets { many: bool, nodes: Vec<Node> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Lit {
    Str(Vec<Part>),
    Int(i64),
    Float(f64),
    Bool(bool),
    /// A value of one of Nilk's style types, evaluated by the runtime.
    Expr(Expr),
}

/// A value expression: constants, constructors and builder methods of
/// Nilk's style types, with literal arguments. Anything else is Rust code.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Expr {
    /// `Colors::RED`, `FontWeight::BOLD`, `AlignItems::Center`.
    Path(String),
    /// `EdgeInsets::symmetric(8, 16)`, `TextStyle::new()`.
    Call { path: String, args: Vec<Lit> },
    /// `<receiver>.font_size(20)`.
    Method {
        receiver: Box<Lit>,
        name: String,
        args: Vec<Lit>,
    },
    /// `[Colors::RED, Colors::BLUE]`.
    Array(Vec<Lit>),
}

/// A piece of a string literal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Part {
    Text(String),
    /// The compiled string's `{hole}` with this index (its value is computed
    /// by compiled code, with the original format spec).
    Hole(u32),
}

impl Lit {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Lit::Str(_) => "a string",
            Lit::Int(_) => "an integer",
            Lit::Float(_) => "a number",
            Lit::Bool(_) => "a boolean",
            Lit::Expr(_) => "a value",
        }
    }
}

/// What a literal setter accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LitKind {
    /// `impl IntoDp`: an integer or a number.
    Dp,
    /// `impl Into<String>`.
    Str,
    Bool,
    /// `u32` / `usize`: a non-negative integer.
    Count,
    /// `f32`: an integer or a number.
    Float,
    /// A value of this type (`Color`, `TextStyle`, ...), checked when the
    /// runtime evaluates it.
    Value(&'static str),
}

impl LitKind {
    pub fn accepts(self, lit: &Lit) -> bool {
        match (self, lit) {
            (LitKind::Dp | LitKind::Float, Lit::Int(_) | Lit::Float(_)) => true,
            (LitKind::Str, Lit::Str(parts)) => parts.iter().all(|p| matches!(p, Part::Text(_))),
            (LitKind::Bool, Lit::Bool(_)) => true,
            (LitKind::Count, Lit::Int(n)) => *n >= 0,
            (LitKind::Value(_), Lit::Expr(_)) => true,
            _ => false,
        }
    }
}

/// A built-in widget the runtime can create from literals alone, and set
/// literal arguments on.
#[derive(Debug)]
pub struct Builtin {
    /// The name as written in `ui!`: `Text`, `Image::network`.
    pub name: &'static str,
    /// The constructor's positional arguments.
    pub positional: &'static [LitKind],
    /// Setters that take a literal.
    pub lits: &'static [(&'static str, LitKind)],
    /// The widget-taking setter: `("children", true)` or `("child", false)`.
    pub widgets: Option<(&'static str, bool)>,
}

impl Builtin {
    pub fn lit(&self, name: &str) -> Option<LitKind> {
        self.lits.iter().find(|(n, _)| *n == name).map(|(_, k)| *k)
    }
}

/// Finds a built-in by the name a call uses (its last segments: `nilk::Text`
/// is `Text`, `nilk::Image::network` is `Image::network`).
pub fn builtin(name: &str) -> Option<&'static Builtin> {
    let segs: Vec<&str> = name.split("::").map(str::trim).collect();
    let short = match segs.as_slice() {
        [.., ty, ctor] if ctor.starts_with(|c: char| c.is_ascii_lowercase()) => {
            format!("{ty}::{ctor}")
        }
        [.., ty] => ty.to_string(),
        [] => return None,
    };
    BUILTINS.iter().find(|b| b.name == short)
}

/// The types whose constructors are values rather than widgets: in a
/// block, `padding: EdgeInsets::all(8)` is a value like `Colors::RED`, so
/// it can become `EdgeInsets::symmetric(8, 16)`. Kept in sync with the
/// runtime by a test in `nilk-core`.
pub const VALUE_TYPES: &[&str] = &[
    "Color",
    "TextStyle",
    "EdgeInsets",
    "BorderRadius",
    "Border",
    "BorderSide",
    "BoxShadow",
    "LinearGradient",
    "BoxDecoration",
    "Alignment",
    "Offset",
    "Style",
    "InputDecoration",
    "Dimension",
];

use LitKind::{Bool, Count, Dp, Str, Value};

const COLOR: LitKind = Value("Color");
const EDGE_INSETS: LitKind = Value("EdgeInsets");

const CHILD: Option<(&str, bool)> = Some(("child", false));
const CHILDREN: Option<(&str, bool)> = Some(("children", true));

/// Kept in sync with the runtime by a test in `nilk-core`.
pub const BUILTINS: &[Builtin] = &[
    Builtin {
        name: "Text",
        positional: &[Str],
        lits: &[
            ("max_lines", Count),
            ("soft_wrap", Bool),
            ("style", Value("TextStyle")),
            ("text_align", Value("TextAlign")),
            ("overflow", Value("TextOverflow")),
        ],
        widgets: None,
    },
    Builtin {
        name: "Button",
        positional: &[],
        lits: &[("label", Str), ("enabled", Bool)],
        widgets: None,
    },
    Builtin {
        name: "Column",
        positional: &[],
        lits: &[
            ("spacing", Dp),
            ("main_axis_alignment", Value("MainAxisAlignment")),
            ("cross_axis_alignment", Value("CrossAxisAlignment")),
            ("main_axis_size", Value("MainAxisSize")),
        ],
        widgets: CHILDREN,
    },
    Builtin {
        name: "Row",
        positional: &[],
        lits: &[
            ("spacing", Dp),
            ("main_axis_alignment", Value("MainAxisAlignment")),
            ("cross_axis_alignment", Value("CrossAxisAlignment")),
            ("main_axis_size", Value("MainAxisSize")),
        ],
        widgets: CHILDREN,
    },
    Builtin {
        name: "Stack",
        positional: &[],
        lits: &[
            ("alignment", Value("Alignment")),
            ("fit", Value("StackFit")),
        ],
        widgets: CHILDREN,
    },
    Builtin {
        name: "Wrap",
        positional: &[],
        lits: &[
            ("spacing", Dp),
            ("run_spacing", Dp),
            ("direction", Value("Axis")),
            ("alignment", Value("WrapAlignment")),
            ("run_alignment", Value("WrapAlignment")),
            ("cross_axis_alignment", Value("WrapCrossAlignment")),
        ],
        widgets: CHILDREN,
    },
    Builtin {
        name: "Fragment",
        positional: &[],
        lits: &[],
        widgets: CHILDREN,
    },
    Builtin {
        name: "View",
        positional: &[],
        lits: &[("style", Value("Style"))],
        widgets: CHILDREN,
    },
    Builtin {
        name: "Container",
        positional: &[],
        lits: &[
            ("width", Dp),
            ("height", Dp),
            ("color", COLOR),
            ("padding", EDGE_INSETS),
            ("margin", EDGE_INSETS),
            ("decoration", Value("BoxDecoration")),
            ("alignment", Value("Alignment")),
        ],
        widgets: CHILD,
    },
    Builtin {
        name: "SizedBox",
        positional: &[],
        lits: &[("width", Dp), ("height", Dp)],
        widgets: CHILD,
    },
    Builtin {
        name: "Center",
        positional: &[],
        lits: &[],
        widgets: CHILD,
    },
    Builtin {
        name: "Expanded",
        positional: &[],
        lits: &[("flex", Dp)],
        widgets: CHILD,
    },
    Builtin {
        name: "Flexible",
        positional: &[],
        lits: &[("flex", Dp)],
        widgets: CHILD,
    },
    Builtin {
        name: "IntrinsicHeight",
        positional: &[],
        lits: &[],
        widgets: CHILD,
    },
    Builtin {
        name: "IntrinsicWidth",
        positional: &[],
        lits: &[],
        widgets: CHILD,
    },
    Builtin {
        name: "Spacer",
        positional: &[],
        lits: &[("flex", Dp)],
        widgets: None,
    },
    Builtin {
        name: "Positioned",
        positional: &[],
        lits: &[
            ("left", Dp),
            ("top", Dp),
            ("right", Dp),
            ("bottom", Dp),
            ("width", Dp),
            ("height", Dp),
        ],
        widgets: CHILD,
    },
    Builtin {
        name: "FittedBox",
        positional: &[],
        lits: &[
            ("fit", Value("BoxFit")),
            ("alignment", Value("Alignment")),
            ("clip", Bool),
        ],
        widgets: CHILD,
    },
    Builtin {
        name: "ClipRRect",
        positional: &[],
        lits: &[],
        widgets: CHILD,
    },
    Builtin {
        name: "SafeArea",
        positional: &[],
        lits: &[
            ("left", Bool),
            ("top", Bool),
            ("right", Bool),
            ("bottom", Bool),
        ],
        widgets: CHILD,
    },
    Builtin {
        name: "KeyboardAvoidingView",
        positional: &[],
        lits: &[],
        widgets: CHILD,
    },
    Builtin {
        name: "SingleChildScrollView",
        positional: &[],
        lits: &[],
        widgets: CHILD,
    },
    Builtin {
        name: "GestureDetector",
        positional: &[],
        lits: &[],
        widgets: CHILD,
    },
    Builtin {
        name: "TextField",
        positional: &[],
        lits: &[
            ("value", Str),
            ("obscure_text", Bool),
            ("max_lines", Count),
            ("enabled", Bool),
        ],
        widgets: None,
    },
    Builtin {
        name: "TextInput",
        positional: &[],
        lits: &[
            ("value", Str),
            ("placeholder", Str),
            ("secure_text_entry", Bool),
            ("editable", Bool),
            ("number_of_lines", Count),
        ],
        widgets: None,
    },
    Builtin {
        name: "Image::network",
        positional: &[Str],
        lits: &[("width", Dp), ("height", Dp)],
        widgets: None,
    },
    Builtin {
        name: "Image::asset",
        positional: &[Str],
        lits: &[("width", Dp), ("height", Dp)],
        widgets: None,
    },
    // Not creatable (they need Rust values), but literal setters can be
    // added to them.
    Builtin {
        name: "ListView",
        positional: &[],
        lits: &[
            ("item_count", Count),
            ("item_extent", Dp),
            ("estimated_item_extent", Dp),
            ("cache_extent", Dp),
            ("end_reached_threshold", Dp),
        ],
        widgets: None,
    },
    Builtin {
        name: "FlatList",
        positional: &[],
        lits: &[
            ("horizontal", Bool),
            ("on_end_reached_threshold", Dp),
            ("estimated_item_size", Dp),
        ],
        widgets: None,
    },
    // Not a widget: the properties a `StyleSheet!` entry can gain at
    // runtime (`Style`'s setters).
    Builtin {
        name: "Style",
        positional: &[],
        lits: &[
            ("flex_direction", Value("FlexDirection")),
            ("justify_content", Value("JustifyContent")),
            ("align_items", Value("AlignItems")),
            ("gap", Dp),
            ("padding", Dp),
            ("padding_horizontal", Dp),
            ("padding_vertical", Dp),
            ("padding_left", Dp),
            ("padding_top", Dp),
            ("padding_right", Dp),
            ("padding_bottom", Dp),
            ("margin", Dp),
            ("margin_horizontal", Dp),
            ("margin_vertical", Dp),
            ("margin_left", Dp),
            ("margin_top", Dp),
            ("margin_right", Dp),
            ("margin_bottom", Dp),
            ("width", Dp),
            ("height", Dp),
            ("flex", Dp),
            ("background_color", COLOR),
            ("border_radius", Dp),
            ("border_width", Dp),
            ("border_color", COLOR),
            ("opacity", LitKind::Float),
            ("color", COLOR),
            ("font_size", Dp),
            ("font_weight", Value("FontWeight")),
            ("text_align", Value("TextAlign")),
        ],
        widgets: None,
    },
];

/// Built-ins that can't be created from literals alone.
pub const NOT_CREATABLE: &[&str] = &["ListView", "FlatList", "Style"];

/// The device-side port the app connects to (forwarded with `adb reverse`).
pub const PORT: u16 = 47474;

// ---------------------------------------------------------------------------
// Debug channel (debug builds only)

/// Port the app listens on for debug requests (forwarded with `adb forward`).
/// Unlike [`PORT`], here the *app* is the server and `cargo nilk mcp` is the
/// client.
pub const DEBUG_PORT: u16 = 47475;

/// Version of the debug-channel protocol.
pub const DEBUG_PROTOCOL: u32 = 1;

/// Sent by the client (`cargo nilk mcp`) to the app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DebugRequest {
    pub version: u32,
    pub kind: DebugRequestKind,
}

impl DebugRequest {
    pub fn tree() -> Self {
        Self {
            version: DEBUG_PROTOCOL,
            kind: DebugRequestKind::Tree,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum DebugRequestKind {
    /// Request the current widget tree.
    Tree,
}

/// Sent by the app in response to a [`DebugRequest`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum DebugReply {
    /// The widget tree at the time of the request.
    Tree { version: u32, nodes: Vec<DebugNode> },
    /// The client sent a protocol version the app doesn't support.
    UnknownVersion { expected: u32 },
}

/// One node in the widget tree returned by [`DebugReply::Tree`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DebugNode {
    pub id: u64,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<DebugFrame>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub children: Vec<DebugNode>,
}

/// Position and size of a node in logical pixels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DebugFrame {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sites_match_by_path_suffix() {
        let compiled = Site {
            file: "examples/todo/src/lib.rs".into(),
            line: 3,
            column: 4,
        };
        let abs = |file: &str| Site {
            file: file.into(),
            line: 3,
            column: 4,
        };
        assert!(abs("/home/me/nilk/examples/todo/src/lib.rs").matches(&compiled));
        assert!(abs("C:\\nilk\\examples\\todo\\src\\lib.rs").matches(&compiled));
        assert!(!abs("/home/me/nilk/examples/feed/src/lib.rs").matches(&compiled));
        assert!(
            !Site {
                line: 4,
                ..abs("/x/examples/todo/src/lib.rs")
            }
            .matches(&compiled)
        );
    }

    #[test]
    fn finds_builtins_by_written_name() {
        assert_eq!(builtin("nilk::Text").unwrap().name, "Text");
        assert_eq!(builtin("Image::network").unwrap().name, "Image::network");
        assert!(builtin("Card").is_none());
        assert!(LitKind::Dp.accepts(&Lit::Int(3)));
        assert!(!LitKind::Count.accepts(&Lit::Int(-1)));
        assert!(!LitKind::Str.accepts(&Lit::Str(vec![Part::Hole(0)])));
    }

    #[test]
    fn round_trips_as_json() {
        let m = Message {
            version: PROTOCOL,
            patches: vec![BlockPatch {
                site: Site {
                    file: "a.rs".into(),
                    line: 1,
                    column: 2,
                },
                roots: vec![Node::Call(Call {
                    origin: Some(0),
                    name: "Text".into(),
                    positional: vec![Some(Lit::Str(vec![
                        Part::Text("n = ".into()),
                        Part::Hole(0),
                    ]))],
                    named: vec![("max_lines".into(), Arg::NewLit(Lit::Int(2)))],
                })],
            }],
        };
        let json = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<Message>(&json).unwrap(), m);
    }
}
