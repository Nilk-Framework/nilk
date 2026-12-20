//! Hot reload, runtime side (feature `hot-reload`).
//!
//! With the feature, every `ui!` / `rsx!` block first asks [`lookup`]
//! whether `cargo nilk` sent a patch for it. Without one it runs its
//! compiled code, unchanged. With one, it runs in two phases:
//!
//! 1. **Evaluate** (generated code, in source order): every compiled call
//!    the patch uses is built with its Rust expressions in their original,
//!    typed positions, and its literals replaced by the patch's values. The
//!    builder goes into a [`Slot`]. `if` conditions, `for` loops and
//!    `{expr}` items are evaluated the same way, into a [`Scope`].
//! 2. **Assemble** ([`render`]): the patch's tree is built from those
//!    slots, plus new built-in widgets made of literals, then converted to
//!    the block's result.
//!
//! Value expressions in a block (`Colors::RED`, `EdgeInsets::all(8)`,
//! `TextStyle::new().font_size(20)`) are patch data too: [`value`]
//! evaluates the patch's version with the registry in `values`.
//! `StyleSheet!` statics are [`Sheet`]s, made again after each change of
//! patches.
//!
//! Patches arrive over TCP from `cargo nilk` (through `adb reverse` on
//! Android), on a background thread; the UI thread picks them up in
//! [`crate::VirtualDom::flush`] and re-renders every component.

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};

pub use nilk_hot::{
    Arg, BlockPatch, Call, DebugFrame, DebugNode, DebugReply, DebugRequest, DebugRequestKind, Lit,
    Message, Node, Part, Reply, Site,
};

use crate::text::UiNode;
use crate::widget::Widget;

mod values;

// ---------------------------------------------------------------------------
// Patch registry

/// A patch, indexed for phase 1.
pub struct Prepared {
    patch: BlockPatch,
    /// Compiled call index → the patch's call (each is used at most once).
    calls: HashMap<u32, Call>,
    /// Compiled `{expr}` / `if` / `for` indices the patch uses.
    used: std::collections::HashSet<u32>,
    /// The block's identity patch (test mode): its values must evaluate to
    /// what the compiled code makes.
    identity: bool,
}

impl Prepared {
    fn new(patch: BlockPatch, identity: bool) -> Prepared {
        let mut p = Prepared {
            calls: HashMap::new(),
            used: Default::default(),
            identity,
            patch,
        };
        let roots = p.patch.roots.clone();
        p.index(&roots);
        p
    }

    fn index(&mut self, nodes: &[Node]) {
        for n in nodes {
            match n {
                Node::Call(c) => {
                    if let Some(i) = c.origin {
                        self.calls.insert(i, c.clone());
                    }
                    for (_, arg) in &c.named {
                        if let Arg::Widgets { nodes, .. } = arg {
                            self.index(nodes);
                        }
                    }
                }
                Node::Expr(i) => {
                    self.used.insert(*i);
                }
                Node::If {
                    index,
                    then,
                    otherwise,
                } => {
                    self.used.insert(*index);
                    self.index(then);
                    self.index(otherwise);
                }
                Node::For { index, body } => {
                    self.used.insert(*index);
                    self.index(body);
                }
            }
        }
    }
}

// Every initializer is `const`; clippy says otherwise on Android, where
// `thread_local!` expands differently.
#[allow(clippy::missing_const_for_thread_local)]
mod tls {
    use super::*;

    thread_local! {
        /// The patches in effect (UI thread).
        pub(super) static PATCHES: RefCell<Vec<Rc<Prepared>>> = const { RefCell::new(Vec::new()) };
        /// Set by [`set_patches`]: picked up by the next flush.
        pub(super) static LOCAL_PENDING: RefCell<Option<Message>> = const { RefCell::new(None) };
        /// Problems while rendering patched blocks, reported after the flush.
        pub(super) static ERRORS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        /// The reply to the last patches applied on this thread.
        pub(super) static LAST_REPLY: RefCell<Option<Reply>> = const { RefCell::new(None) };
        /// Bumped whenever new patches take effect (style sheets
        /// re-evaluate).
        pub(super) static GENERATION: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
        /// Style sheets made on this thread: by the address of their
        /// static, the generation they were made in and their value.
        pub(super) static SHEETS: RefCell<HashMap<usize, (u64, &'static dyn Any)>> = RefCell::new(HashMap::new());
        /// Identity patches, by the address of their JSON (test mode).
        pub(super) static IDENTITY: RefCell<Vec<(usize, Option<Rc<Prepared>>)>> = const { RefCell::new(Vec::new()) };
    }
}
use tls::{ERRORS, GENERATION, IDENTITY, LAST_REPLY, LOCAL_PENDING, PATCHES, SHEETS};

/// From the network thread.
static PENDING: Mutex<Option<Message>> = Mutex::new(None);

/// Replaces the patches in effect on this thread, from the next flush
/// (tests, and anything driving a `VirtualDom` without the network).
pub fn set_patches(message: Message) {
    LOCAL_PENDING.with_borrow_mut(|p| *p = Some(message));
}

/// Takes new patches, if any arrived: `true` if they changed (every
/// component must re-render).
pub(crate) fn drain() -> bool {
    let message = LOCAL_PENDING
        .with_borrow_mut(Option::take)
        .or_else(|| PENDING.lock().ok().and_then(|mut p| p.take()));
    let Some(message) = message else {
        return false;
    };
    if message.version != nilk_hot::PROTOCOL {
        // Keep the patches in effect; the reply makes `cargo nilk` rebuild.
        ERRORS.with_borrow_mut(|e| {
            e.clear();
            e.push(format!(
                "this app speaks hot reload protocol {}, cargo nilk sent {}: \
                 use matching versions of nilk and cargo-nilk",
                nilk_hot::PROTOCOL,
                message.version
            ));
        });
        return true;
    }
    GENERATION.set(GENERATION.get() + 1);
    let prepared = message
        .patches
        .into_iter()
        .map(|p| Rc::new(Prepared::new(p, false)))
        .collect();
    PATCHES.with_borrow_mut(|p| *p = prepared);
    ERRORS.with_borrow_mut(Vec::clear);
    true
}

/// After a flush that applied new patches: tells `cargo nilk` how it went.
pub(crate) fn report() {
    let errors = ERRORS.with_borrow_mut(std::mem::take);
    let reply = if errors.is_empty() {
        Reply::Applied
    } else {
        Reply::Failed(errors.join("\n"))
    };
    send(&reply);
    LAST_REPLY.with_borrow_mut(|r| *r = Some(reply));
}

/// The reply to the patches last applied on this thread (tests).
pub fn last_reply() -> Option<Reply> {
    LAST_REPLY.with_borrow_mut(Option::take)
}

/// Whether tests asked for every block to render through its identity
/// patch (`NILK_HOT_IDENTITY=1`): checks that the hot path builds exactly
/// what the compiled code builds.
fn identity_mode() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("NILK_HOT_IDENTITY").is_some_and(|v| v != "0"))
}

/// The patch for the block whose first token was at `file:line:column`.
/// `identity` is the block's own patch as JSON (for the identity test
/// mode).
pub fn lookup(file: &str, line: u32, column: u32, identity: &'static str) -> Option<Rc<Prepared>> {
    let site = Site {
        file: file.to_string(),
        line,
        column,
    };
    let found = PATCHES.with_borrow(|ps| ps.iter().find(|p| p.patch.site.matches(&site)).cloned());
    if found.is_some() || !identity_mode() || identity.is_empty() {
        return found;
    }
    let key = identity.as_ptr() as usize;
    IDENTITY.with_borrow_mut(|cache| {
        if let Some((_, p)) = cache.iter().find(|(k, _)| *k == key) {
            return p.clone();
        }
        let p = serde_json::from_str::<BlockPatch>(identity)
            .ok()
            .map(|p| Rc::new(Prepared::new(p, true)));
        cache.push((key, p.clone()));
        p
    })
}

// ---------------------------------------------------------------------------
// Phase 1: scopes and slots

/// The compiled parts of a block (or of one `for` iteration) the patch
/// uses, evaluated.
pub struct Scope<'a> {
    patch: Rc<Prepared>,
    calls: HashMap<u32, Box<dyn AnySlot + 'a>>,
    exprs: HashMap<u32, Box<dyn Any>>,
    ifs: HashMap<u32, bool>,
    fors: HashMap<u32, Vec<Scope<'a>>>,
}

/// The patch's view of one compiled call.
pub struct CallPatch {
    patch: Rc<Prepared>,
    index: u32,
}

impl CallPatch {
    fn call(&self) -> &Call {
        &self.patch.calls[&self.index]
    }

    /// The new value of literal positional argument `k`.
    pub fn pos(&self, k: usize) -> Option<&Lit> {
        self.call().positional.get(k).and_then(Option::as_ref)
    }

    /// The new value of the compiled literal argument `name`.
    pub fn named(&self, name: &str) -> Option<&Lit> {
        self.call().named.iter().find_map(|(n, a)| match a {
            Arg::Lit(l) if n == name => Some(l),
            _ => None,
        })
    }

    /// Whether this is an identity patch (test mode).
    pub fn identity(&self) -> bool {
        self.patch.identity
    }
}

impl<'a> Scope<'a> {
    pub fn new(patch: &Rc<Prepared>) -> Scope<'a> {
        Scope {
            patch: patch.clone(),
            calls: HashMap::new(),
            exprs: HashMap::new(),
            ifs: HashMap::new(),
            fors: HashMap::new(),
        }
    }

    /// A scope for one iteration of a `for`.
    pub fn iteration(&self) -> Scope<'a> {
        Scope::new(&self.patch)
    }

    /// `Some` if the patch uses compiled call `i`.
    pub fn call(&self, i: u32) -> Option<CallPatch> {
        self.patch.calls.contains_key(&i).then(|| CallPatch {
            patch: self.patch.clone(),
            index: i,
        })
    }

    /// Whether the patch uses compiled `{expr}` / `if` / `for` `i`.
    pub fn wants(&self, i: u32) -> bool {
        self.patch.used.contains(&i)
    }

    pub fn put_call(&mut self, i: u32, slot: Box<dyn AnySlot + 'a>) {
        self.calls.insert(i, slot);
    }

    pub fn put_expr<N: 'static>(&mut self, i: u32, node: N) {
        self.exprs.insert(i, Box::new(node));
    }

    pub fn put_if(&mut self, i: u32, cond: bool) {
        self.ifs.insert(i, cond);
    }

    pub fn put_for(&mut self, i: u32, iterations: Vec<Scope<'a>>) {
        self.fors.insert(i, iterations);
    }
}

/// A literal in compiled code that a patch can change.
pub trait FromLit: Sized {
    fn from_lit(lit: &Lit) -> Option<Self>;
}

macro_rules! from_int {
    ($($t:ty),*) => {$(
        impl FromLit for $t {
            fn from_lit(lit: &Lit) -> Option<Self> {
                match lit {
                    Lit::Int(i) => <$t>::try_from(*i).ok(),
                    _ => None,
                }
            }
        }
    )*};
}
from_int!(i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);

macro_rules! from_float {
    ($($t:ty),*) => {$(
        impl FromLit for $t {
            fn from_lit(lit: &Lit) -> Option<Self> {
                match lit {
                    Lit::Int(i) => Some(*i as $t),
                    Lit::Float(f) => Some(*f as $t),
                    _ => None,
                }
            }
        }
    )*};
}
from_float!(f32, f64);

impl FromLit for bool {
    fn from_lit(lit: &Lit) -> Option<Self> {
        match lit {
            Lit::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

impl FromLit for String {
    fn from_lit(lit: &Lit) -> Option<Self> {
        match lit {
            Lit::Str(parts) => parts
                .iter()
                .map(|p| match p {
                    Part::Text(t) => Some(t.as_str()),
                    Part::Hole(_) => None,
                })
                .collect(),
            _ => None,
        }
    }
}

impl FromLit for &'static str {
    fn from_lit(lit: &Lit) -> Option<Self> {
        String::from_lit(lit).map(intern)
    }
}

/// A `&'static str` for `s`, leaked once per distinct string (patched
/// string literals in a development build).
fn intern(s: String) -> &'static str {
    static STRINGS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut strings = STRINGS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = strings.iter().find(|x| ***x == s) {
        return found;
    }
    let leaked: &'static str = Box::leak(s.into_boxed_str());
    strings.push(leaked);
    leaked
}

/// A patch the compiled code can't take. Logged now (blocks can render
/// after the reply, like list rows scrolled into view) and reported with
/// the reply to the patches.
fn error(msg: String) {
    log::error!("hot reload: {msg}; rebuild to see this edit");
    ERRORS.with_borrow_mut(|e| e.push(msg));
}

/// `orig`, or the patch's value `v` for it.
pub fn lit<T: FromLit>(orig: T, v: Option<&Lit>) -> T {
    match v {
        None => orig,
        Some(v) => T::from_lit(v).unwrap_or_else(|| {
            error(format!(
                "{} can't replace a {} literal",
                v.kind_name(),
                std::any::type_name::<T>()
            ));
            orig
        }),
    }
}

/// `orig` (a value expression, like `Colors::RED`), or the patch's value
/// `v` for it, evaluated.
pub fn value<T: 'static>(orig: T, v: Option<&Lit>, identity: bool) -> T {
    let Some(v) = v else {
        return orig;
    };
    let fail = |msg: String| {
        if identity {
            panic!("hot reload identity check: {msg}");
        }
        error(msg);
    };
    match values::eval(v) {
        Ok(new) => match new.downcast::<T>() {
            Ok(new) => {
                if identity && values::equal(&orig, &*new) == Some(false) {
                    fail(format!(
                        "{v:?} evaluates differently from the compiled code"
                    ));
                }
                *new
            }
            Err(new) => {
                fail(format!(
                    "a {} can't replace a {}",
                    values::type_name((*new).type_id()).unwrap_or("value"),
                    short_type::<T>()
                ));
                orig
            }
        },
        // A user's constant or type, as compiled.
        Err(values::EvalError::Unknown(_)) if identity => orig,
        Err(e) => {
            fail(e.to_string());
            orig
        }
    }
}

/// Sets the literals and values a patch adds to a compiled call (only
/// style sheets use this: blocks add them in phase 2).
pub fn extra<B: HotBuilder>(mut b: B, c: &CallPatch) -> B {
    for (name, arg) in &c.call().named {
        if let Arg::NewLit(lit) = arg {
            b = match b.set_lit(name, lit) {
                Ok(b) => b,
                Err((b, e)) => {
                    error(format!("`{}`: {e}", c.call().name));
                    b
                }
            };
        }
    }
    b
}

/// A `StyleSheet!` static in a hot build: evaluated again (and leaked: this
/// is a development build) after each change of patches. Like patches, per
/// thread.
pub struct Sheet<T: 'static> {
    make: fn() -> T,
}

impl<T: 'static> Sheet<T> {
    pub const fn new(make: fn() -> T) -> Sheet<T> {
        Sheet { make }
    }
}

impl<T: 'static> std::ops::Deref for Sheet<T> {
    type Target = T;

    fn deref(&self) -> &T {
        let key = std::ptr::from_ref(self) as usize;
        let generation = GENERATION.get();
        let cached = SHEETS.with_borrow(|s| match s.get(&key) {
            Some((g, t)) if *g == generation => t.downcast_ref::<T>(),
            _ => None,
        });
        if let Some(t) = cached {
            return t;
        }
        // Made outside the borrow: making a sheet may read another.
        let t: &'static T = Box::leak(Box::new((self.make)()));
        SHEETS.with_borrow_mut(|s| s.insert(key, (generation, t)));
        t
    }
}

/// A piece of a compiled string literal with holes.
pub enum P {
    Text(&'static str),
    Hole(u32),
}

/// A string with holes: the patch's text around the compiled `holes`
/// (already formatted), or the compiled string.
pub fn string(v: Option<&Lit>, holes: &[String], orig: &[P]) -> String {
    let mut out = String::new();
    match v {
        Some(Lit::Str(parts)) => {
            for p in parts {
                match p {
                    Part::Text(t) => out.push_str(t),
                    Part::Hole(i) => match holes.get(*i as usize) {
                        Some(h) => out.push_str(h),
                        None => error(format!("string hole {i} doesn't exist")),
                    },
                }
            }
        }
        Some(other) => error(format!("{} can't replace a string", other.kind_name())),
        None => {
            for p in orig {
                match p {
                    P::Text(t) => out.push_str(t),
                    P::Hole(i) => out.push_str(&holes[*i as usize]),
                }
            }
        }
    }
    out
}

/// Sets a literal on a builder: `Err` gives the builder back.
pub type LitFn<B> = fn(B, &str, &Lit) -> Result<B, (B, String)>;
/// Gives a builder child widgets: `Err` gives the builder back.
pub type WidgetsFn<B> = fn(B, &str, Vec<Widget>) -> Result<B, (B, String)>;

/// Built-in widgets that can be set up at runtime: literal setters and
/// their widget-taking setter.
pub trait HotBuilder: Sized {
    fn set_lit(self, name: &str, lit: &Lit) -> Result<Self, (Self, String)>;
    fn set_widgets(self, name: &str, widgets: Vec<Widget>) -> Result<Self, (Self, String)> {
        let _ = widgets;
        Err((self, format!("no widget setter `{name}`")))
    }
}

/// Autoref specialisation: `(&Probe::of(&b)).hot()` is `Some` for
/// [`HotBuilder`]s, `None` otherwise.
pub struct Probe<B>(PhantomData<B>);

impl<B> Probe<B> {
    pub fn of(_: &B) -> Probe<B> {
        Probe(PhantomData)
    }
}

pub trait ViaHot<B> {
    fn hot(&self) -> Option<(LitFn<B>, WidgetsFn<B>)>;
}

impl<B: HotBuilder> ViaHot<B> for Probe<B> {
    fn hot(&self) -> Option<(LitFn<B>, WidgetsFn<B>)> {
        Some((B::set_lit, B::set_widgets))
    }
}

pub trait ViaNone<B> {
    fn hot(&self) -> Option<(LitFn<B>, WidgetsFn<B>)>;
}

impl<B> ViaNone<B> for &Probe<B> {
    fn hot(&self) -> Option<(LitFn<B>, WidgetsFn<B>)> {
        None
    }
}

/// The type a compiled call evaluates to (`F`), for the code that uses it.
pub struct Witness<F>(PhantomData<fn() -> F>);

impl<F> Witness<F> {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Witness<F> {
        Witness(PhantomData)
    }

    pub fn of<B, N>(_: &Slot<'_, B, F, N>) -> Witness<F> {
        Witness(PhantomData)
    }
}

/// How a call's value is stored, and taken back by the call it is an
/// argument of: widgets as their node (so another widget can take their
/// place), other values (`EdgeInsets::all(8)`) as they are.
type ToAny = fn(Box<dyn Any>) -> Box<dyn Any>;

pub struct Pick<T> {
    to_any: ToAny,
    _t: PhantomData<fn() -> T>,
}

impl<T> Clone for Pick<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Pick<T> {}

fn node_of<F: UiNode + 'static>(f: Box<dyn Any>) -> Box<dyn Any>
where
    F::Node: 'static,
{
    match f.downcast::<F>() {
        Ok(f) => Box::new(f.into_node()),
        Err(f) => f,
    }
}

fn same(f: Box<dyn Any>) -> Box<dyn Any> {
    f
}

pub trait PickNode<F: UiNode> {
    fn pick(&self) -> Pick<F::Node>;
}

impl<F: UiNode + 'static> PickNode<F> for Witness<F>
where
    F::Node: 'static,
{
    fn pick(&self) -> Pick<F::Node> {
        Pick {
            to_any: node_of::<F>,
            _t: PhantomData,
        }
    }
}

pub trait PickValue<F> {
    fn pick(&self) -> Pick<F>;
}

impl<F> PickValue<F> for &Witness<F> {
    fn pick(&self) -> Pick<F> {
        Pick {
            to_any: same,
            _t: PhantomData,
        }
    }
}

/// The child widgets (and nested values) phase 2 gives a compiled call,
/// by argument name. `N` is the call's node type: what its children are.
pub struct Widgets<N> {
    given: Vec<(String, Vec<Box<dyn Any>>)>,
    _n: PhantomData<fn() -> N>,
}

impl<N> Widgets<N> {
    fn take(&mut self, name: &str) -> Vec<Box<dyn Any>> {
        match self.given.iter().position(|(n, _)| n == name) {
            Some(i) => self.given.remove(i).1,
            None => Vec::new(),
        }
    }

    /// `name: Call(..)`: one value.
    pub fn value<T: 'static>(&mut self, pick: Pick<T>, name: &str) -> Result<T, String> {
        let mut v = self.take(name);
        if v.len() != 1 {
            return Err(format!("`{name}` needs exactly one value"));
        }
        (pick.to_any)(v.pop().unwrap())
            .downcast::<T>()
            .map(|t| *t)
            .map_err(|_| format!("`{name}` can't take this value without a rebuild"))
    }
}

impl<N: HotNode> Widgets<N> {
    /// `children: [..]`.
    pub fn many(&mut self, name: &str) -> Result<Vec<N>, String> {
        downcast_all(self.take(name))
    }

    /// `child: ..` given as items (`rsx!` children).
    pub fn one(&mut self, name: &str) -> Result<N, String> {
        self.many(name).map(N::join)
    }
}

/// Ties a call's children to its node type.
pub fn done<F: UiNode>(f: F, _: &Widgets<F::Node>) -> F {
    f
}

/// A compiled call's builder, waiting for phase 2.
pub trait AnySlot {
    fn set_lit(&mut self, name: &str, lit: &Lit) -> Result<(), String>;
    fn set_widgets(&mut self, name: &str, nodes: Vec<Box<dyn Any>>) -> Result<(), String>;
    fn into_node(self: Box<Self>) -> Result<Box<dyn Any>, String>;
}

type Finish<'a, B, F, N> = Box<dyn FnOnce(B, &mut Widgets<N>) -> Result<F, String> + 'a>;

/// A call's builder `B` before its widget arguments, the code that gives
/// it them (`finish`, making an `F`), and how `F` is stored.
pub struct Slot<'a, B, F, N> {
    b: Option<B>,
    hot: Option<(LitFn<B>, WidgetsFn<B>)>,
    /// The compiled call's widget arguments.
    names: &'static [&'static str],
    widgets: Widgets<N>,
    finish: Option<Finish<'a, B, F, N>>,
    pick: Option<ToAny>,
}

impl<'a, B: 'a, F: 'static, N: 'a> Slot<'a, B, F, N> {
    pub fn new(
        b: B,
        hot: Option<(LitFn<B>, WidgetsFn<B>)>,
        names: &'static [&'static str],
        finish: impl FnOnce(B, &mut Widgets<N>) -> Result<F, String> + 'a,
    ) -> Self {
        Slot {
            b: Some(b),
            hot,
            names,
            widgets: Widgets {
                given: Vec::new(),
                _n: PhantomData,
            },
            finish: Some(Box::new(finish)),
            pick: None,
        }
    }

    pub fn boxed<T>(mut self, pick: Pick<T>) -> Box<dyn AnySlot + 'a> {
        self.pick = Some(pick.to_any);
        Box::new(self)
    }
}

impl<'a, B, F: 'static, N> AnySlot for Slot<'a, B, F, N> {
    fn set_lit(&mut self, name: &str, lit: &Lit) -> Result<(), String> {
        let Some((set, _)) = self.hot else {
            return Err(format!(
                "`{name}` can't be set on {} without a rebuild",
                short_type::<B>()
            ));
        };
        let b = self.b.take().expect("slot used once");
        let (b, result) = match set(b, name, lit) {
            Ok(b) => (b, Ok(())),
            Err((b, e)) => (b, Err(e)),
        };
        self.b = Some(b);
        result
    }

    fn set_widgets(&mut self, name: &str, nodes: Vec<Box<dyn Any>>) -> Result<(), String> {
        if self.names.contains(&name) {
            self.widgets.given.push((name.to_string(), nodes));
            return Ok(());
        }
        let Some((_, set)) = self.hot else {
            return Err(format!(
                "`{name}` can't be set on {} without a rebuild",
                short_type::<B>()
            ));
        };
        let nodes = downcast_all::<Widget>(nodes)?;
        let b = self.b.take().expect("slot used once");
        let (b, result) = match set(b, name, nodes) {
            Ok(b) => (b, Ok(())),
            Err((b, e)) => (b, Err(e)),
        };
        self.b = Some(b);
        result
    }

    fn into_node(mut self: Box<Self>) -> Result<Box<dyn Any>, String> {
        let b = self.b.take().expect("slot used once");
        let finish = self.finish.take().expect("slot used once");
        let f = finish(b, &mut self.widgets)?;
        let pick = self.pick.unwrap_or(same);
        Ok(pick(Box::new(f)))
    }
}

fn short_type<T>() -> &'static str {
    let name = std::any::type_name::<T>();
    let base = name.split('<').next().unwrap_or(name);
    base.rsplit("::").next().unwrap_or(base)
}

fn downcast_all<N: 'static>(nodes: Vec<Box<dyn Any>>) -> Result<Vec<N>, String> {
    nodes
        .into_iter()
        .map(|n| {
            n.downcast::<N>()
                .map(|n| *n)
                .map_err(|_| format!("a child is not a {}", short_type::<N>()))
        })
        .collect()
}

/// What a block (or a single-child setter) evaluates to.
pub trait HotNode: Sized + 'static {
    fn join(nodes: Vec<Self>) -> Self;
}

impl HotNode for Widget {
    fn join(mut nodes: Vec<Self>) -> Self {
        match nodes.len() {
            0 => Widget::Empty,
            1 => nodes.pop().unwrap(),
            _ => nodes.into(),
        }
    }
}

impl HotNode for crate::text::TextSpan {
    fn join(mut nodes: Vec<Self>) -> Self {
        if nodes.len() == 1 {
            nodes.pop().unwrap()
        } else {
            crate::text::TextSpan::new().children(nodes)
        }
    }
}

/// Several nodes as one child.
pub fn one<N: HotNode>(nodes: Vec<N>) -> N {
    N::join(nodes)
}

// ---------------------------------------------------------------------------
// Phase 2: assembly

/// Builds the patched block from `scope`. On a problem, logs it, reports it
/// to `cargo nilk` (which rebuilds the app), and renders nothing.
pub fn render<N: HotNode>(mut scope: Scope<'_>) -> N {
    let patch = scope.patch.clone();
    let built = assemble(&patch.patch.roots, &mut scope)
        .and_then(downcast_all::<N>)
        .map(N::join);
    match built {
        Ok(n) => n,
        Err(e) => {
            error(format!(
                "{}:{}: {e}",
                patch.patch.site.file, patch.patch.site.line
            ));
            N::join(Vec::new())
        }
    }
}

fn assemble(nodes: &[Node], scope: &mut Scope<'_>) -> Result<Vec<Box<dyn Any>>, String> {
    let mut out = Vec::new();
    for n in nodes {
        match n {
            Node::Call(c) => out.push(call(c, scope)?),
            Node::Expr(i) => out.push(
                scope
                    .exprs
                    .remove(i)
                    .ok_or_else(|| format!("item {i} was not evaluated"))?,
            ),
            Node::If {
                index,
                then,
                otherwise,
            } => {
                let cond = *scope
                    .ifs
                    .get(index)
                    .ok_or_else(|| format!("`if` {index} was not evaluated"))?;
                // As compiled: the branch is one widget.
                let branch = assemble(if cond { then } else { otherwise }, scope)?;
                out.push(Box::new(Widget::join(downcast_all(branch)?)));
            }
            Node::For { index, body } => {
                let iterations = scope
                    .fors
                    .remove(index)
                    .ok_or_else(|| format!("`for` {index} was not evaluated"))?;
                // As compiled: a fragment of one widget per iteration (keys
                // apply within it).
                let mut each = Vec::new();
                for mut it in iterations {
                    each.push(Widget::join(downcast_all(assemble(body, &mut it)?)?));
                }
                out.push(Box::new(Widget::from(each)));
            }
        }
    }
    Ok(out)
}

fn call(c: &Call, scope: &mut Scope<'_>) -> Result<Box<dyn Any>, String> {
    let mut slot = match c.origin {
        Some(i) => scope
            .calls
            .remove(&i)
            .ok_or_else(|| format!("`{}` was not evaluated", c.name))?,
        None => builtins::create(&c.name, &c.positional)?,
    };
    for (name, arg) in &c.named {
        match arg {
            // Set by the compiled code in phase 1.
            Arg::Lit(_) if c.origin.is_some() => {}
            Arg::Lit(lit) | Arg::NewLit(lit) => slot
                .set_lit(name, lit)
                .map_err(|e| format!("`{}`: {e}", c.name))?,
            Arg::Widgets { nodes, .. } => {
                let children = assemble(nodes, scope)?;
                slot.set_widgets(name, children)
                    .map_err(|e| format!("`{}`: {e}", c.name))?;
            }
        }
    }
    slot.into_node().map_err(|e| format!("`{}`: {e}", c.name))
}
// Built-in widgets

mod builtins {
    use super::*;
    use crate::*;

    fn conv<T: values::HotArg>(name: &str, lit: &Lit) -> Result<T, String> {
        values::arg(name, lit)
    }

    /// `HotBuilder` for a built-in: its literal setters (name: Rust type of
    /// the value) and its widget setter.
    macro_rules! hot_builder {
        ($ty:ty { $($lit:ident: $t:ty),* $(,)? } $(widgets: $w:ident $many:ident)?) => {
            impl HotBuilder for $ty {
                #[allow(unused_variables, unreachable_code)]
                fn set_lit(self, name: &str, lit: &Lit) -> Result<Self, (Self, String)> {
                    match name {
                        $(stringify!($lit) => match conv::<$t>(name, lit) {
                            Ok(v) => Ok(self.$lit(v)),
                            Err(e) => Err((self, e)),
                        },)*
                        _ => Err((self, format!("`{name}` can't be set at runtime"))),
                    }
                }
                $(
                fn set_widgets(self, name: &str, widgets: Vec<Widget>) -> Result<Self, (Self, String)> {
                    if name == stringify!($w) {
                        Ok(hot_builder!(@set self, $w, $many, widgets))
                    } else {
                        Err((self, format!("no widget setter `{name}`")))
                    }
                }
                )?
            }
        };
        (@set $b:ident, $w:ident, many, $ws:ident) => { $b.$w($ws) };
        (@set $b:ident, $w:ident, single, $ws:ident) => { $b.$w(one($ws)) };
    }

    hot_builder!(Text {
        max_lines: u32,
        soft_wrap: bool,
        style: TextStyle,
        text_align: TextAlign,
        overflow: TextOverflow,
    });
    hot_builder!(Button {
        label: String,
        enabled: bool
    });
    hot_builder!(Column {
        spacing: f32,
        main_axis_alignment: MainAxisAlignment,
        cross_axis_alignment: CrossAxisAlignment,
        main_axis_size: MainAxisSize,
    } widgets: children many);
    hot_builder!(Row {
        spacing: f32,
        main_axis_alignment: MainAxisAlignment,
        cross_axis_alignment: CrossAxisAlignment,
        main_axis_size: MainAxisSize,
    } widgets: children many);
    hot_builder!(Stack { alignment: Alignment, fit: StackFit } widgets: children many);
    hot_builder!(Wrap {
        spacing: f32,
        run_spacing: f32,
        direction: Axis,
        alignment: WrapAlignment,
        run_alignment: WrapAlignment,
        cross_axis_alignment: WrapCrossAlignment,
    } widgets: children many);
    hot_builder!(Fragment {} widgets: children many);
    hot_builder!(View { style: Style } widgets: children many);
    hot_builder!(Container {
        width: Dimension,
        height: Dimension,
        color: Color,
        padding: EdgeInsets,
        margin: EdgeInsets,
        decoration: BoxDecoration,
        alignment: Alignment,
    } widgets: child single);
    hot_builder!(Style {
        flex_direction: FlexDirection,
        justify_content: JustifyContent,
        align_items: AlignItems,
        gap: f32,
        padding: f32,
        padding_horizontal: f32,
        padding_vertical: f32,
        padding_left: f32,
        padding_top: f32,
        padding_right: f32,
        padding_bottom: f32,
        margin: f32,
        margin_horizontal: f32,
        margin_vertical: f32,
        margin_left: f32,
        margin_top: f32,
        margin_right: f32,
        margin_bottom: f32,
        width: Dimension,
        height: Dimension,
        flex: f32,
        background_color: Color,
        border_radius: f32,
        border_width: f32,
        border_color: Color,
        opacity: f32,
        color: Color,
        font_size: f32,
        font_weight: FontWeight,
        text_align: TextAlign,
        position: Position,
        top: Dimension,
        left: Dimension,
        right: Dimension,
        bottom: Dimension,
        flex_wrap: FlexWrap,
        align_self: AlignSelf,
        flex_grow: f32,
        flex_shrink: f32,
        flex_basis: Dimension,
        min_width: Dimension,
        max_width: Dimension,
        min_height: Dimension,
        max_height: Dimension,
        aspect_ratio: f32,
        overflow: Overflow,
        border_top_left_radius: f32,
        border_top_right_radius: f32,
        border_bottom_right_radius: f32,
        border_bottom_left_radius: f32,
        border_top_width: f32,
        border_right_width: f32,
        border_bottom_width: f32,
        border_left_width: f32,
        border_top_color: Color,
        border_right_color: Color,
        border_bottom_color: Color,
        border_left_color: Color,
        shadow_color: Color,
        shadow_offset: Offset,
        shadow_opacity: f32,
        shadow_radius: f32,
        elevation: f32,
        transform: ViewTransform,
        z_index: i32,
        font_family: &'static str,
        font_style: FontStyle,
        letter_spacing: f32,
        line_height: f32,
        text_decoration_line: TextDecoration,
        text_decoration_color: Color,
        text_decoration_style: TextDecorationStyle,
        text_transform: TextTransform,
        text_shadow_color: Color,
        text_shadow_offset: Offset,
        text_shadow_radius: f32,
        max_font_size_multiplier: f32,
    });
    hot_builder!(SizedBox { width: Dimension, height: Dimension } widgets: child single);
    hot_builder!(Center {} widgets: child single);
    hot_builder!(IntrinsicHeight {} widgets: child single);
    hot_builder!(IntrinsicWidth {} widgets: child single);
    hot_builder!(Expanded { flex: f32 } widgets: child single);
    hot_builder!(Flexible { flex: f32 } widgets: child single);
    hot_builder!(Spacer { flex: f32 });
    hot_builder!(Positioned { left: Dimension, top: Dimension, right: Dimension, bottom: Dimension, width: Dimension, height: Dimension } widgets: child single);
    hot_builder!(FittedBox { fit: BoxFit, alignment: Alignment, clip: bool } widgets: child single);
    hot_builder!(ClipRRect {} widgets: child single);
    hot_builder!(ClipOval {} widgets: child single);
    hot_builder!(ClipPath { path: ShapePath } widgets: child single);
    hot_builder!(ShaderMask { gradient: Gradient } widgets: child single);
    hot_builder!(ColorFiltered { color_filter: ColorFilter } widgets: child single);
    hot_builder!(Transform { transform: ViewTransform, scale: f32, rotate: f32, z_index: i32 } widgets: child single);
    hot_builder!(SafeArea { left: bool, top: bool, right: bool, bottom: bool } widgets: child single);
    hot_builder!(SingleChildScrollView {} widgets: child single);
    hot_builder!(KeyboardAvoidingView {} widgets: child single);
    hot_builder!(GestureDetector {} widgets: child single);
    hot_builder!(TextField {
        value: String,
        decoration: InputDecoration,
        style: TextStyle,
        obscure_text: bool,
        max_lines: u32,
        enabled: bool
    });
    hot_builder!(TextInput {
        value: String,
        placeholder: String,
        placeholder_text_color: Color,
        style: TextStyle,
        secure_text_entry: bool,
        editable: bool,
        number_of_lines: u32
    });
    hot_builder!(Image {
        width: Dimension,
        height: Dimension,
        fit: BoxFit,
        resize_mode: ResizeMode,
        color: Color,
        tint_color: Color
    });
    hot_builder!(ListView {
        item_count: usize,
        item_extent: f32,
        estimated_item_extent: f32,
        cache_extent: f32,
        end_reached_threshold: f32
    });

    impl<T: 'static> HotBuilder for FlatList<T> {
        fn set_lit(self, name: &str, lit: &Lit) -> Result<Self, (Self, String)> {
            match name {
                "horizontal" => match conv::<bool>(name, lit) {
                    Ok(v) => Ok(self.horizontal(v)),
                    Err(e) => Err((self, e)),
                },
                "on_end_reached_threshold" => match conv::<f32>(name, lit) {
                    Ok(v) => Ok(self.on_end_reached_threshold(v)),
                    Err(e) => Err((self, e)),
                },
                "estimated_item_size" => match conv::<f32>(name, lit) {
                    Ok(v) => Ok(self.estimated_item_size(v)),
                    Err(e) => Err((self, e)),
                },
                _ => Err((self, format!("`{name}` can't be set at runtime"))),
            }
        }
    }

    fn slot<B: HotBuilder + UiNode + 'static>(b: B) -> Box<dyn AnySlot> {
        let finish = |b, _: &mut Widgets<Widget>| Ok(b);
        Slot::new(b, Some((B::set_lit, B::set_widgets)), &[], finish).boxed(Pick::<Widget> {
            to_any: node_of::<B>,
            _t: PhantomData,
        })
    }

    fn str_arg(name: &str, positional: &[Option<Lit>]) -> Result<String, String> {
        match positional {
            [Some(lit)] => conv(name, lit),
            _ => Err(format!("`{name}` takes one string")),
        }
    }

    /// A new built-in widget, from its name and literal positional
    /// arguments (see `nilk_hot::BUILTINS`).
    pub(super) fn create(
        name: &str,
        positional: &[Option<Lit>],
    ) -> Result<Box<dyn AnySlot>, String> {
        let short = nilk_hot::builtin(name)
            .ok_or_else(|| format!("`{name}` can't be created at runtime"))?
            .name;
        let none = |slot: Box<dyn AnySlot>| {
            if positional.is_empty() {
                Ok(slot)
            } else {
                Err(format!("`{name}` takes no positional arguments"))
            }
        };
        match short {
            "Text" => Ok(slot(Text::new(str_arg(name, positional)?))),
            "Image::network" => Ok(slot(Image::network(str_arg(name, positional)?))),
            "Image::asset" => Ok(slot(Image::asset(str_arg(name, positional)?))),
            "Button" => none(slot(Button::new())),
            "Column" => none(slot(Column::new())),
            "Row" => none(slot(Row::new())),
            "Stack" => none(slot(Stack::new())),
            "Wrap" => none(slot(Wrap::new())),
            "Fragment" => none(slot(Fragment::new())),
            "View" => none(slot(View::new())),
            "Container" => none(slot(Container::new())),
            "SizedBox" => none(slot(SizedBox::new())),
            "Center" => none(slot(Center::new())),
            "Expanded" => none(slot(Expanded::new())),
            "Flexible" => none(slot(Flexible::new())),
            "IntrinsicHeight" => none(slot(IntrinsicHeight::new())),
            "IntrinsicWidth" => none(slot(IntrinsicWidth::new())),
            "Spacer" => none(slot(Spacer::new())),
            "Positioned" => none(slot(Positioned::new())),
            "FittedBox" => none(slot(FittedBox::new())),
            "ClipRRect" => none(slot(ClipRRect::new())),
            "SafeArea" => none(slot(SafeArea::new())),
            "SingleChildScrollView" => none(slot(SingleChildScrollView::new())),
            "KeyboardAvoidingView" => none(slot(KeyboardAvoidingView::new())),
            "GestureDetector" => none(slot(GestureDetector::new())),
            "TextField" => none(slot(TextField::new())),
            "TextInput" => none(slot(TextInput::new())),
            other => Err(format!("`{other}` can't be created at runtime")),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use nilk_hot::{BUILTINS, LitKind, NOT_CREATABLE};

        fn sample(kind: LitKind) -> Lit {
            match kind {
                LitKind::Dp | LitKind::Float => Lit::Float(2.5),
                LitKind::Str => Lit::Str(vec![Part::Text("x".into())]),
                LitKind::Bool => Lit::Bool(true),
                LitKind::Count => Lit::Int(3),
                LitKind::Value(ty) => {
                    let path = |p: &str| Lit::Expr(nilk_hot::Expr::Path(p.into()));
                    let call = |p: &str, args: Vec<Lit>| {
                        Lit::Expr(nilk_hot::Expr::Call {
                            path: p.into(),
                            args,
                        })
                    };
                    let method = |recv: Lit, name: &str, args: Vec<Lit>| {
                        Lit::Expr(nilk_hot::Expr::Method {
                            receiver: Box::new(recv),
                            name: name.into(),
                            args,
                        })
                    };
                    match ty {
                        "Color" => path("Colors::RED"),
                        "EdgeInsets" => call("EdgeInsets::all", vec![Lit::Int(2)]),
                        "TextStyle" => method(
                            call("TextStyle::new", vec![]),
                            "font_size",
                            vec![Lit::Int(3)],
                        ),
                        "BoxDecoration" => method(
                            call("BoxDecoration::new", vec![]),
                            "color",
                            vec![path("Colors::RED")],
                        ),
                        "Style" => method(call("Style::new", vec![]), "gap", vec![Lit::Int(2)]),
                        "Alignment" => path("Alignment::CENTER"),
                        "BoxFit" => path("BoxFit::Cover"),
                        "FontWeight" => path("FontWeight::BOLD"),
                        "MainAxisAlignment" | "JustifyContent" | "WrapAlignment" => {
                            path(&format!("{ty}::End"))
                        }
                        "CrossAxisAlignment" | "AlignItems" | "WrapCrossAlignment" => {
                            path(&format!("{ty}::Center"))
                        }
                        "MainAxisSize" => path("MainAxisSize::Min"),
                        "StackFit" => path("StackFit::Expand"),
                        "Axis" => path("Axis::Vertical"),
                        "TextAlign" => path("TextAlign::Center"),
                        "TextOverflow" => path("TextOverflow::Ellipsis"),
                        "FlexDirection" => path("FlexDirection::Row"),
                        other => panic!("no sample for {other}"),
                    }
                }
            }
        }

        /// Every entry of the shared table works here.
        #[test]
        fn builtins_table_matches_the_runtime() {
            for b in BUILTINS {
                let positional: Vec<_> = b.positional.iter().map(|k| Some(sample(*k))).collect();
                if b.name == "Style" {
                    // Not a widget: style sheets set its properties.
                    let mut style = Style::new();
                    for (name, kind) in b.lits {
                        style = style
                            .set_lit(name, &sample(*kind))
                            .unwrap_or_else(|(_, e)| panic!("Style.{name}: {e}"));
                    }
                    assert!(style.set_lit("nope", &Lit::Bool(true)).is_err());
                    continue;
                }
                let mut s = if NOT_CREATABLE.contains(&b.name) {
                    match b.name {
                        "ListView" => slot(ListView::builder()),
                        "FlatList" => slot(FlatList::<u8>::new()),
                        other => panic!("{other}"),
                    }
                } else {
                    create(b.name, &positional).unwrap_or_else(|e| panic!("{}: {e}", b.name))
                };
                for (name, kind) in b.lits {
                    s.set_lit(name, &sample(*kind))
                        .unwrap_or_else(|e| panic!("{}.{name}: {e}", b.name));
                }
                if let Some((name, _)) = b.widgets {
                    s.set_widgets(name, vec![Box::new(Widget::Empty)])
                        .unwrap_or_else(|e| panic!("{}.{name}: {e}", b.name));
                }
                assert!(s.set_lit("nope", &Lit::Bool(true)).is_err());
                s.into_node().unwrap();
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Transport

type Waker = Arc<dyn Fn() + Send + Sync>;

static WAKER: Mutex<Option<Waker>> = Mutex::new(None);
static WRITER: Mutex<Option<std::net::TcpStream>> = Mutex::new(None);

// ---------------------------------------------------------------------------
// Debug channel (compiled in with `hot-reload` feature, debug builds only)

/// The last debug tree snapshot, serialized as JSON.
static DEBUG_SNAPSHOT: Mutex<Option<String>> = Mutex::new(None);

/// Called by `VirtualDom::flush` after each commit to cache the tree.
pub(crate) fn set_debug_snapshot(json: String) {
    *DEBUG_SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner()) = Some(json);
}

/// Connects to `cargo nilk` (once per process) and keeps listening for
/// patches. `waker` asks the UI thread to flush; it is replaced on each
/// call (a new Activity, say).
pub(crate) fn start(waker: Option<Waker>) {
    let Some(waker) = waker else {
        return;
    };
    *WAKER.lock().unwrap_or_else(|e| e.into_inner()) = Some(waker);
    pub(super) static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let spawned = std::thread::Builder::new()
            .name("nilk-hot-reload".into())
            .spawn(listen);
        if let Err(e) = spawned {
            log::warn!("hot reload: could not start: {e}");
        }
        // Debug channel: the app listens, MCP connects.
        #[cfg(debug_assertions)]
        {
            let spawned = std::thread::Builder::new()
                .name("nilk-debug".into())
                .spawn(listen_debug);
            if let Err(e) = spawned {
                log::warn!("debug channel: could not start: {e}");
            }
        }
    });
}

fn listen() {
    use std::io::BufRead;
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], nilk_hot::PORT));
    let mut announced = false;
    loop {
        let Ok(stream) =
            std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(1))
        else {
            std::thread::sleep(std::time::Duration::from_secs(1));
            continue;
        };
        if !announced {
            log::info!("hot reload: connected to cargo nilk");
            announced = true;
        }
        *WRITER.lock().unwrap_or_else(|e| e.into_inner()) = stream.try_clone().ok();
        for line in std::io::BufReader::new(stream).lines() {
            let Ok(line) = line else { break };
            match serde_json::from_str::<Message>(&line) {
                Ok(m) => {
                    log::info!("hot reload: {} block(s) patched", m.patches.len());
                    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(m);
                    if let Some(w) = WAKER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                        w();
                    }
                }
                Err(e) => log::warn!("hot reload: bad message: {e}"),
            }
        }
        *WRITER.lock().unwrap_or_else(|e| e.into_inner()) = None;
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
}

fn send(reply: &Reply) {
    use std::io::Write;
    let mut writer = WRITER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(w) = writer.as_mut()
        && let Ok(json) = serde_json::to_string(reply)
        && writeln!(w, "{json}").is_err()
    {
        *writer = None;
    }
}

/// Debug server: listens on [`nilk_hot::DEBUG_PORT`], answers tree requests.
/// Compiled only in debug builds (the `#[cfg(debug_assertions)]` guard in
/// `start` ensures this thread is never spawned in release).
#[cfg(debug_assertions)]
fn listen_debug() {
    use std::io::{BufRead, Write};
    use std::net::TcpListener;

    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], nilk_hot::DEBUG_PORT));
    let listener = match TcpListener::bind(addr) {
        Ok(l) => l,
        Err(e) => {
            log::warn!("debug channel: could not bind {addr}: {e}");
            return;
        }
    };
    log::info!("debug channel: listening on {addr}");
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let peer = stream.peer_addr().ok();
        log::debug!("debug channel: connection from {peer:?}");
        let mut reader = std::io::BufReader::new(stream.try_clone().unwrap_or_else(|_| {
            // If try_clone fails we can't reply; just drop the connection.
            panic!("debug channel: try_clone failed")
        }));
        let mut writer = stream;
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let req: nilk_hot::DebugRequest = match serde_json::from_str(line.trim()) {
                Ok(r) => r,
                Err(e) => {
                    log::warn!("debug channel: bad request: {e}");
                    break;
                }
            };
            if req.version != nilk_hot::DEBUG_PROTOCOL {
                let reply = nilk_hot::DebugReply::UnknownVersion {
                    expected: nilk_hot::DEBUG_PROTOCOL,
                };
                if let Ok(json) = serde_json::to_string(&reply) {
                    let _ = writeln!(writer, "{json}");
                }
                break;
            }
            let reply = match req.kind {
                nilk_hot::DebugRequestKind::Tree => {
                    let snapshot = DEBUG_SNAPSHOT
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone()
                        .unwrap_or_else(|| "[]".to_string());
                    // snapshot is already a JSON array of DebugNode
                    let nodes: Vec<nilk_hot::DebugNode> =
                        serde_json::from_str(&snapshot).unwrap_or_default();
                    nilk_hot::DebugReply::Tree {
                        version: nilk_hot::DEBUG_PROTOCOL,
                        nodes,
                    }
                }
            };
            match serde_json::to_string(&reply) {
                Ok(json) => {
                    if writeln!(writer, "{json}").is_err() {
                        break;
                    }
                }
                Err(e) => {
                    log::warn!("debug channel: could not serialize reply: {e}");
                    break;
                }
            }
        }
    }
}
