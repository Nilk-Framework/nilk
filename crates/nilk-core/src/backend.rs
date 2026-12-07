//! The mutation-based interface every renderer implements.

use std::fmt;

/// Identifies a native node. Allocated by the core (never reused within a
/// `VirtualDom`), so backends only map it to their own handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub u64);

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// The kinds of native node Phase 2 knows about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NodeKind {
    /// A container that stacks its children vertically.
    Column,
    /// A text label. Content is set with [`Backend::set_text`].
    Text,
    /// A push button. Props: `label` (Str), `enabled` (Bool).
    Button,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PropValue {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    /// The prop was removed: restore the native default.
    Unset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EventKind {
    Press,
}

/// Renderer interface. All methods are called on the UI thread, in the
/// order the changes must be applied.
pub trait Backend {
    /// Creates a detached native node.
    fn create_node(&mut self, id: NodeId, kind: NodeKind);
    fn set_prop(&mut self, node: NodeId, name: &str, value: &PropValue);
    fn set_text(&mut self, node: NodeId, text: &str);
    /// Inserts `child` into `parent` so that it ends up at `index`. If
    /// `child` is already a child of `parent` this is a move: `index` is its
    /// position after it has been taken out.
    fn insert_child(&mut self, parent: NodeId, child: NodeId, index: usize);
    /// Detaches `child` from `parent` (it is destroyed separately).
    fn remove_child(&mut self, parent: NodeId, child: NodeId);
    /// Starts or stops reporting `event` on `node`. Reported events go to
    /// `VirtualDom::handle_event`.
    fn set_event_handler(&mut self, node: NodeId, event: EventKind, enabled: bool);
    /// Releases a native node. Its children have already been destroyed.
    fn destroy_node(&mut self, node: NodeId);
    /// Attaches the root container to the screen.
    fn mount_root(&mut self, node: NodeId);
    /// Asks the platform to call `VirtualDom::flush` soon, from its main
    /// loop. Called at most once per batch of updates.
    fn request_flush(&mut self);
}
