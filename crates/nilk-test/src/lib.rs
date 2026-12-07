//! Test support: a [`MockBackend`] that records every operation and checks
//! it against a model of the native tree, and a [`TestApp`] harness.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;

use nilk_core::{
    Backend, Event, EventKind, NodeId, NodeKind, PressEvent, PropValue, VirtualDom, Widget,
    component_fn,
};

/// One recorded backend call.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Create(NodeId, NodeKind),
    SetProp(NodeId, String, PropValue),
    SetText(NodeId, String),
    Insert {
        parent: NodeId,
        child: NodeId,
        index: usize,
    },
    Remove {
        parent: NodeId,
        child: NodeId,
    },
    Listen(NodeId, EventKind, bool),
    Destroy(NodeId),
    MountRoot(NodeId),
    RequestFlush,
}

/// Compact form used in test assertions, e.g. `insert #2 <- #3 @0`.
impl fmt::Display for Op {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Op::Create(id, kind) => write!(f, "create {id} {kind:?}"),
            Op::SetProp(id, name, value) => {
                write!(f, "set_prop {id} {name}=")?;
                match value {
                    PropValue::Str(s) => write!(f, "{s:?}"),
                    PropValue::Int(v) => write!(f, "{v}"),
                    PropValue::Float(v) => write!(f, "{v}"),
                    PropValue::Bool(v) => write!(f, "{v}"),
                    PropValue::Unset => write!(f, "unset"),
                }
            }
            Op::SetText(id, text) => write!(f, "set_text {id} {text:?}"),
            Op::Insert {
                parent,
                child,
                index,
            } => write!(f, "insert {parent} <- {child} @{index}"),
            Op::Remove { parent, child } => write!(f, "remove {parent} -/- {child}"),
            Op::Listen(id, event, on) => {
                write!(
                    f,
                    "listen {id} {event:?} {}",
                    if *on { "on" } else { "off" }
                )
            }
            Op::Destroy(id) => write!(f, "destroy {id}"),
            Op::MountRoot(id) => write!(f, "mount_root {id}"),
            Op::RequestFlush => write!(f, "request_flush"),
        }
    }
}

#[derive(Debug)]
struct MockNode {
    kind: NodeKind,
    text: String,
    props: BTreeMap<String, PropValue>,
    children: Vec<NodeId>,
    parent: Option<NodeId>,
    events: BTreeSet<EventKind>,
}

/// Records operations and maintains the native tree they describe.
/// Invalid sequences (unknown nodes, double insert, destroying a node that
/// still has children...) panic immediately.
#[derive(Default)]
pub struct MockBackend {
    ops: Vec<Op>,
    nodes: HashMap<NodeId, MockNode>,
    root: Option<NodeId>,
}

impl MockBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes the operations recorded since the last call.
    pub fn take_ops(&mut self) -> Vec<Op> {
        std::mem::take(&mut self.ops)
    }

    fn node(&mut self, id: NodeId) -> &mut MockNode {
        self.nodes
            .get_mut(&id)
            .unwrap_or_else(|| panic!("op on unknown or destroyed node {id}"))
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn text(&self, id: NodeId) -> &str {
        &self.nodes[&id].text
    }

    pub fn prop(&self, id: NodeId, name: &str) -> Option<&PropValue> {
        self.nodes[&id].props.get(name)
    }

    /// Depth-first search from the root for a node.
    pub fn find(
        &self,
        pred: impl Fn(NodeKind, &str, &BTreeMap<String, PropValue>) -> bool,
    ) -> Option<NodeId> {
        let mut stack: Vec<NodeId> = self.root.into_iter().collect();
        while let Some(id) = stack.pop() {
            let n = &self.nodes[&id];
            if pred(n.kind, &n.text, &n.props) {
                return Some(id);
            }
            stack.extend(n.children.iter().rev());
        }
        None
    }

    /// The mounted tree as indented text, e.g. `View\n  Text "a"`.
    pub fn tree(&self) -> String {
        fn walk(b: &MockBackend, id: NodeId, depth: usize, out: &mut String) {
            let n = &b.nodes[&id];
            out.push_str(&"  ".repeat(depth));
            match n.kind {
                NodeKind::Column => out.push_str("Column"),
                NodeKind::Text => out.push_str(&format!("Text {:?}", n.text)),
                NodeKind::Button => match n.props.get("label") {
                    Some(PropValue::Str(l)) => out.push_str(&format!("Button {l:?}")),
                    _ => out.push_str("Button"),
                },
            }
            out.push('\n');
            for &c in &n.children {
                walk(b, c, depth + 1, out);
            }
        }
        let mut out = String::new();
        if let Some(root) = self.root {
            walk(self, root, 0, &mut out);
        }
        out
    }
}

impl Backend for MockBackend {
    fn create_node(&mut self, id: NodeId, kind: NodeKind) {
        self.ops.push(Op::Create(id, kind));
        let old = self.nodes.insert(
            id,
            MockNode {
                kind,
                text: String::new(),
                props: BTreeMap::new(),
                children: Vec::new(),
                parent: None,
                events: BTreeSet::new(),
            },
        );
        assert!(old.is_none(), "node {id} created twice");
    }

    fn set_prop(&mut self, node: NodeId, name: &str, value: &PropValue) {
        self.ops
            .push(Op::SetProp(node, name.to_owned(), value.clone()));
        let n = self.node(node);
        if *value == PropValue::Unset {
            n.props.remove(name);
        } else {
            n.props.insert(name.to_owned(), value.clone());
        }
    }

    fn set_text(&mut self, node: NodeId, text: &str) {
        self.ops.push(Op::SetText(node, text.to_owned()));
        self.node(node).text = text.to_owned();
    }

    fn insert_child(&mut self, parent: NodeId, child: NodeId, index: usize) {
        self.ops.push(Op::Insert {
            parent,
            child,
            index,
        });
        match self.node(child).parent {
            Some(p) if p == parent => self.node(parent).children.retain(|&c| c != child),
            Some(p) => panic!("insert {child} into {parent}: already a child of {p}"),
            None => {}
        }
        let list = &mut self.node(parent).children;
        assert!(
            index <= list.len(),
            "insert {child} into {parent} at {index}: out of bounds"
        );
        list.insert(index, child);
        self.node(child).parent = Some(parent);
    }

    fn remove_child(&mut self, parent: NodeId, child: NodeId) {
        self.ops.push(Op::Remove { parent, child });
        assert_eq!(
            self.node(child).parent,
            Some(parent),
            "remove {child}: not a child of {parent}"
        );
        self.node(parent).children.retain(|&c| c != child);
        self.node(child).parent = None;
    }

    fn set_event_handler(&mut self, node: NodeId, event: EventKind, enabled: bool) {
        self.ops.push(Op::Listen(node, event, enabled));
        let events = &mut self.node(node).events;
        if enabled {
            assert!(events.insert(event), "{node} already listens to {event:?}");
        } else {
            assert!(
                events.remove(&event),
                "{node} was not listening to {event:?}"
            );
        }
    }

    fn destroy_node(&mut self, node: NodeId) {
        self.ops.push(Op::Destroy(node));
        let n = self
            .nodes
            .remove(&node)
            .unwrap_or_else(|| panic!("destroy unknown node {node}"));
        assert!(
            n.children.is_empty(),
            "destroy {node}: children must be destroyed first"
        );
        if let Some(p) = n.parent.and_then(|parent| self.nodes.get_mut(&parent)) {
            p.children.retain(|&c| c != node);
        }
    }

    fn mount_root(&mut self, node: NodeId) {
        self.ops.push(Op::MountRoot(node));
        self.root = Some(node);
    }

    fn request_flush(&mut self) {
        self.ops.push(Op::RequestFlush);
    }
}

/// A mounted app on a [`MockBackend`].
pub struct TestApp {
    pub dom: VirtualDom,
    pub backend: MockBackend,
}

impl TestApp {
    /// Creates and mounts `root` (typically `App::new()`).
    pub fn new(root: impl Into<Widget>) -> Self {
        let mut dom = VirtualDom::new(root);
        let mut backend = MockBackend::new();
        dom.rebuild(&mut backend);
        TestApp { dom, backend }
    }

    /// Mounts a root component given as a closure (it may use hooks).
    pub fn with(render: impl Fn() -> Widget + 'static) -> Self {
        Self::new(component_fn(render))
    }

    /// Operations since the last call, in their compact text form.
    pub fn log(&mut self) -> Vec<String> {
        self.backend.take_ops().iter().map(Op::to_string).collect()
    }

    /// Delivers a press to `node` (like the platform does). Does not flush.
    pub fn press(&mut self, node: NodeId) {
        assert!(
            self.dom
                .handle_event(&mut self.backend, node, Event::Press(PressEvent)),
            "no press handler on {node}"
        );
    }

    /// Presses the button whose label is `label`, then flushes.
    pub fn press_button(&mut self, label: &str) {
        let id = self.button(label);
        self.press(id);
        self.flush();
    }

    /// Runs `f` (e.g. signal writes from outside the app), then schedules
    /// and flushes like the platform would.
    pub fn update(&mut self, f: impl FnOnce()) {
        f();
        self.dom.schedule(&mut self.backend);
        self.flush();
    }

    /// What the platform does when its main loop runs the requested flush.
    pub fn flush(&mut self) {
        self.dom.flush(&mut self.backend);
    }

    pub fn button(&self, label: &str) -> NodeId {
        self.backend
            .find(|k, _, p| {
                k == NodeKind::Button && p.get("label") == Some(&PropValue::Str(label.into()))
            })
            .unwrap_or_else(|| panic!("no button labelled {label:?}\n{}", self.backend.tree()))
    }

    pub fn text_node(&self, text: &str) -> NodeId {
        self.backend
            .find(|k, t, _| k == NodeKind::Text && t == text)
            .unwrap_or_else(|| panic!("no text {text:?}\n{}", self.backend.tree()))
    }

    pub fn tree(&self) -> String {
        self.backend.tree()
    }
}
