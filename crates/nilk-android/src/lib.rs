//! Android backend for Nilk.
//!
//! # FFI surface
//! [`export_app!`] generates the JNI entry points in the app's `cdylib`:
//!
//! | Kotlin                                       | Rust            |
//! |----------------------------------------------|-----------------|
//! | `NilkActivity.nativeStart(activity)`         | [`start`]       |
//! | `NilkActivity.nativeFlush()`                 | [`flush`]       |
//! | `NilkActivity.nativeStop()`                  | [`stop`]        |
//! | `NilkTapListener.nativeOnTap(nodeId: Long)`  | [`on_tap`]      |
//!
//! Rust calls back into Kotlin for two things: constructing views, and
//! `NilkActivity.requestFlush()`, which posts `nativeFlush` to the main
//! `Handler`. That is how `Backend::request_flush` reaches the main loop.
//!
//! # Main thread
//! - Every entry point is invoked by the Android framework on the UI thread
//!   (`onCreate`, `onDestroy`, `onClick`, and the main-`Looper` `Handler`).
//! - All state (including the `VirtualDom`) lives in a `thread_local!`.
//! - The backend borrows the per-call `JNIEnv`, which is `!Send`.
//! - Debug builds assert `Looper.myLooper() == Looper.getMainLooper()`.
//!
//! # Handles
//! Each native view is held in a JNI `GlobalRef` keyed by [`NodeId`];
//! `destroy_node` drops it. `nativeStop` unmounts the tree, so every
//! reference is released. Per-call local references are scoped with
//! `with_local_frame`.
#![cfg(target_os = "android")]

use std::cell::RefCell;
use std::collections::HashMap;

use jni::JNIEnv;
use jni::objects::{GlobalRef, JObject, JValue};
use jni::sys::jlong;
use nilk_core::{
    Backend, Event, EventKind, NodeId, NodeKind, PressEvent, PropValue, VirtualDom, Widget,
};

#[doc(hidden)]
pub use jni;

/// Generates the JNI entry points for an app whose root component is
/// `$app` (a `#[component]` without required props; mounted as
/// `$app::new()`). Use it once, in the `cdylib`.
#[macro_export]
macro_rules! export_app {
    ($app:ty) => {
        // SAFETY: (no_mangle) unique JNI symbol; signature matches the
        // Kotlin `external fun nativeStart(activity: Activity)`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeStart<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
            activity: $crate::jni::objects::JObject<'local>,
        ) {
            $crate::start(env, activity, <$app>::new());
        }

        // SAFETY: (no_mangle) unique JNI symbol; matches `nativeFlush()`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeFlush<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
        ) {
            $crate::flush(env);
        }

        // SAFETY: (no_mangle) unique JNI symbol; matches `nativeStop()`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeStop<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
        ) {
            $crate::stop(env);
        }

        // SAFETY: (no_mangle) unique JNI symbol; matches
        // `NilkTapListener.nativeOnTap(nodeId: Long)`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkTapListener_nativeOnTap<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
            node_id: $crate::jni::sys::jlong,
        ) {
            $crate::on_tap(env, node_id);
        }
    };
}

const LOG_TAG: &str = "nilk";

/// Per-Activity state. Lives only on the UI thread.
struct State {
    activity: GlobalRef,
    nodes: HashMap<NodeId, GlobalRef>,
    dom: VirtualDom,
}

thread_local! {
    // The initializer is already `const`; clippy 1.100 still flags it here.
    #[allow(clippy::missing_const_for_thread_local)]
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn init_logging() {
    // The library stays loaded across Activity recreations; initialise once.
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(log::LevelFilter::Debug)
                .with_tag(LOG_TAG),
        );
        nilk_core::install_panic_hook();
    });
}

/// Runs `f` with the state and a backend for this call's `JNIEnv`.
fn with_state(
    env: &mut JNIEnv<'_>,
    what: &str,
    f: impl FnOnce(&mut VirtualDom, &mut AndroidBackend<'_, '_>),
) {
    STATE.with(|cell| {
        // Entry points are only called from the UI thread's event loop,
        // never from inside each other, so this borrow never overlaps
        // another; try_borrow_mut turns a violation into a logged panic.
        let mut guard = cell
            .try_borrow_mut()
            .expect("re-entrant call into nilk state");
        let Some(State {
            activity,
            nodes,
            dom,
        }) = guard.as_mut()
        else {
            log::warn!("{what} after nativeStop; ignoring");
            return;
        };
        let mut backend = AndroidBackend {
            env,
            activity,
            nodes,
        };
        f(dom, &mut backend);
    });
}

/// Implementation of `NilkActivity.nativeStart(activity)`.
#[doc(hidden)]
pub fn start(mut env: JNIEnv<'_>, activity: JObject<'_>, root: impl Into<Widget>) {
    init_logging();
    nilk_core::ffi_guard("nativeStart", (), || {
        debug_assert_main_thread(&mut env);
        log::info!("nativeStart: mounting app");
        // A recreated Activity without nativeStop: drop the stale state
        // (and its VirtualDom) first.
        STATE.with_borrow_mut(|s| *s = None);

        let activity = env.new_global_ref(&activity);
        let activity = check(&mut env, activity, "new_global_ref(activity)");
        STATE.with_borrow_mut(|s| {
            *s = Some(State {
                activity,
                nodes: HashMap::new(),
                dom: VirtualDom::new(root),
            })
        });
        with_state(&mut env, "nativeStart", |dom, b| dom.rebuild(b));
    });
}

/// Implementation of `NilkActivity.nativeFlush()`.
#[doc(hidden)]
pub fn flush(mut env: JNIEnv<'_>) {
    nilk_core::ffi_guard("nativeFlush", (), || {
        debug_assert_main_thread(&mut env);
        with_state(&mut env, "nativeFlush", |dom, b| dom.flush(b));
    });
}

/// Implementation of `NilkActivity.nativeStop()`.
#[doc(hidden)]
pub fn stop(mut env: JNIEnv<'_>) {
    nilk_core::ffi_guard("nativeStop", (), || {
        debug_assert_main_thread(&mut env);
        with_state(&mut env, "nativeStop", |dom, b| dom.unmount(b));
        let state = STATE.with_borrow_mut(Option::take);
        if let Some(state) = state {
            log::info!("nativeStop: {} view references left", state.nodes.len());
        }
    });
}

/// Implementation of `NilkTapListener.nativeOnTap(nodeId)`.
#[doc(hidden)]
pub fn on_tap(mut env: JNIEnv<'_>, node_id: jlong) {
    nilk_core::ffi_guard("nativeOnTap", (), || {
        debug_assert_main_thread(&mut env);
        let node = NodeId(node_id as u64);
        with_state(&mut env, "nativeOnTap", |dom, b| {
            dom.handle_event(b, node, Event::Press(PressEvent));
        });
    });
}

/// [`Backend`] over JNI, constructed per call around that call's `JNIEnv`.
struct AndroidBackend<'a, 'local> {
    env: &'a mut JNIEnv<'local>,
    activity: &'a GlobalRef,
    nodes: &'a mut HashMap<NodeId, GlobalRef>,
}

const GRAVITY_CENTER: i32 = 17;
const GRAVITY_CENTER_HORIZONTAL: i32 = 1;
const VERTICAL: i32 = 1;

impl AndroidBackend<'_, '_> {
    fn view(&self, id: NodeId) -> GlobalRef {
        // GlobalRef is an Arc internally; cloning creates no JNI reference.
        self.nodes
            .get(&id)
            .unwrap_or_else(|| panic!("unknown node {id}"))
            .clone()
    }

    /// Runs `f` in a JNI local frame (freeing its local references) and
    /// logs-and-panics on any JNI error.
    fn frame<T>(
        &mut self,
        what: &str,
        f: impl FnOnce(&mut JNIEnv<'_>) -> jni::errors::Result<T>,
    ) -> T {
        let result = self.env.with_local_frame(16, |env| f(env));
        check(self.env, result, what)
    }

    fn set_char_sequence(&mut self, id: NodeId, text: &str) {
        let view = self.view(id);
        self.frame("setText", |env| {
            let jtext = env.new_string(text)?;
            env.call_method(
                view.as_obj(),
                "setText",
                "(Ljava/lang/CharSequence;)V",
                &[JValue::Object(&jtext)],
            )?;
            Ok(())
        });
    }
}

fn op(args: std::fmt::Arguments<'_>) {
    if cfg!(debug_assertions) {
        log::debug!("op: {args}");
    }
}

impl Backend for AndroidBackend<'_, '_> {
    fn create_node(&mut self, id: NodeId, kind: NodeKind) {
        op(format_args!("create {id} {kind:?}"));
        let activity = self.activity.clone();
        let global = self.frame("create_node", |env| {
            let ctx = [JValue::Object(activity.as_obj())];
            let sig = "(Landroid/content/Context;)V";
            let view = match kind {
                NodeKind::Column => {
                    let layout = env.new_object("android/widget/LinearLayout", sig, &ctx)?;
                    env.call_method(&layout, "setOrientation", "(I)V", &[JValue::Int(VERTICAL)])?;
                    env.call_method(
                        &layout,
                        "setGravity",
                        "(I)V",
                        &[JValue::Int(GRAVITY_CENTER_HORIZONTAL)],
                    )?;
                    layout
                }
                NodeKind::Text => {
                    let text = env.new_object("android/widget/TextView", sig, &ctx)?;
                    env.call_method(&text, "setTextSize", "(F)V", &[JValue::Float(20.0)])?;
                    env.call_method(&text, "setGravity", "(I)V", &[JValue::Int(GRAVITY_CENTER)])?;
                    text
                }
                NodeKind::Button => env.new_object("android/widget/Button", sig, &ctx)?,
            };
            env.new_global_ref(&view)
        });
        self.nodes.insert(id, global);
    }

    fn set_prop(&mut self, node: NodeId, name: &str, value: &PropValue) {
        op(format_args!("set_prop {node} {name}={value:?}"));
        match (name, value) {
            ("label", PropValue::Str(s)) => self.set_char_sequence(node, s),
            ("label", PropValue::Unset) => self.set_char_sequence(node, ""),
            ("enabled", PropValue::Bool(_) | PropValue::Unset) => {
                let enabled = !matches!(value, PropValue::Bool(false));
                let view = self.view(node);
                self.frame("setEnabled", |env| {
                    env.call_method(
                        view.as_obj(),
                        "setEnabled",
                        "(Z)V",
                        &[JValue::Bool(enabled.into())],
                    )?;
                    Ok(())
                });
            }
            _ => log::warn!("unsupported prop {name}={value:?} on {node}"),
        }
    }

    fn set_text(&mut self, node: NodeId, text: &str) {
        op(format_args!("set_text {node} {text:?}"));
        self.set_char_sequence(node, text);
    }

    fn insert_child(&mut self, parent: NodeId, child: NodeId, index: usize) {
        op(format_args!("insert {parent} <- {child} @{index}"));
        let (parent, child) = (self.view(parent), self.view(child));
        self.frame("insert_child", |env| {
            // Android throws if a view that already has a parent is added:
            // a move is remove + add.
            let current = env
                .call_method(
                    child.as_obj(),
                    "getParent",
                    "()Landroid/view/ViewParent;",
                    &[],
                )?
                .l()?;
            if env.is_same_object(&current, parent.as_obj())? {
                env.call_method(
                    parent.as_obj(),
                    "removeView",
                    "(Landroid/view/View;)V",
                    &[JValue::Object(child.as_obj())],
                )?;
            }
            env.call_method(
                parent.as_obj(),
                "addView",
                "(Landroid/view/View;I)V",
                &[JValue::Object(child.as_obj()), JValue::Int(index as i32)],
            )?;
            Ok(())
        });
    }

    fn remove_child(&mut self, parent: NodeId, child: NodeId) {
        op(format_args!("remove {parent} -/- {child}"));
        let (parent, child) = (self.view(parent), self.view(child));
        self.frame("remove_child", |env| {
            env.call_method(
                parent.as_obj(),
                "removeView",
                "(Landroid/view/View;)V",
                &[JValue::Object(child.as_obj())],
            )?;
            Ok(())
        });
    }

    fn set_event_handler(&mut self, node: NodeId, event: EventKind, enabled: bool) {
        op(format_args!("listen {node} {event:?} {enabled}"));
        let EventKind::Press = event;
        let view = self.view(node);
        self.frame("setOnClickListener", |env| {
            let listener = if enabled {
                // Carries only the NodeId; the view retains it.
                env.new_object(
                    "dev/nilk/NilkTapListener",
                    "(J)V",
                    &[JValue::Long(node.0 as jlong)],
                )?
            } else {
                JObject::null()
            };
            env.call_method(
                view.as_obj(),
                "setOnClickListener",
                "(Landroid/view/View$OnClickListener;)V",
                &[JValue::Object(&listener)],
            )?;
            Ok(())
        });
    }

    fn destroy_node(&mut self, node: NodeId) {
        op(format_args!("destroy {node}"));
        // Dropping the GlobalRef deletes it; the view is garbage-collected
        // once nothing else references it.
        self.nodes.remove(&node);
    }

    fn mount_root(&mut self, node: NodeId) {
        op(format_args!("mount_root {node}"));
        let (activity, root) = (self.activity.clone(), self.view(node));
        self.frame("setContentView", |env| {
            env.call_method(
                root.as_obj(),
                "setGravity",
                "(I)V",
                &[JValue::Int(GRAVITY_CENTER)],
            )?;
            env.call_method(
                activity.as_obj(),
                "setContentView",
                "(Landroid/view/View;)V",
                &[JValue::Object(root.as_obj())],
            )?;
            Ok(())
        });
    }

    fn request_flush(&mut self) {
        op(format_args!("request_flush"));
        let activity = self.activity.clone();
        self.frame("requestFlush", |env| {
            env.call_method(activity.as_obj(), "requestFlush", "()V", &[])?;
            Ok(())
        });
    }
}

/// Unwraps a JNI result. On error, logs and clears any pending Java
/// exception (so it cannot propagate into Kotlin), then panics; the panic is
/// caught and logged by the surrounding `ffi_guard`.
fn check<T>(env: &mut JNIEnv<'_>, result: jni::errors::Result<T>, what: &str) -> T {
    match result {
        Ok(value) => value,
        Err(err) => {
            if env.exception_check().unwrap_or(false) {
                // Prints the Java stack trace to Logcat, then clears it.
                let _ = env.exception_describe();
                let _ = env.exception_clear();
            }
            panic!("JNI call failed in {what}: {err}");
        }
    }
}

/// Debug-only check that we are on the Android main (UI) thread.
fn debug_assert_main_thread(env: &mut JNIEnv<'_>) {
    if cfg!(debug_assertions) {
        let on_main = env.with_local_frame(4, |env| -> jni::errors::Result<bool> {
            let looper = "android/os/Looper";
            let sig = "()Landroid/os/Looper;";
            let mine = env.call_static_method(looper, "myLooper", sig, &[])?.l()?;
            let main = env
                .call_static_method(looper, "getMainLooper", sig, &[])?
                .l()?;
            env.is_same_object(&mine, &main)
        });
        let on_main = check(env, on_main, "main-thread check");
        assert!(on_main, "Nilk UI entry point called off the main thread");
    }
}
