//! Android backend for Nilk.
//!
//! # FFI surface
//! [`export_app!`] generates three JNI entry points in the app's `cdylib`:
//!
//! | Kotlin                                      | Rust               |
//! |---------------------------------------------|--------------------|
//! | `NilkActivity.nativeStart(activity)`        | [`start`]          |
//! | `NilkActivity.nativeStop()`                 | [`stop`]           |
//! | `NilkTapListener.nativeOnTap(viewId: Long)` | [`on_tap`]         |
//!
//! # Main thread
//! - All three entry points are only ever invoked by the Android framework
//!   on the UI thread (`Activity.onCreate`, `Activity.onDestroy`,
//!   `View.OnClickListener.onClick`).
//! - All state lives in a `thread_local!`, so it is only reachable from the
//!   thread that created it.
//! - The backend borrows the per-call `JNIEnv`, which is `!Send`, so it
//!   cannot be moved to another thread.
//! - Debug builds also assert `Looper.myLooper() == Looper.getMainLooper()`
//!   at every entry point.
//!
//! # Handles
//! Every native view is held in a JNI `GlobalRef` stored in a table keyed by
//! [`ViewId`]. Dropping the state in [`stop`] deletes every global
//! reference. Per-call local references are scoped with `with_local_frame`.
#![cfg(target_os = "android")]

use std::cell::RefCell;
use std::collections::HashMap;

use jni::JNIEnv;
use jni::objects::{GlobalRef, JObject, JValue};
use jni::sys::jlong;
use nilk_core::{AppFn, Backend, Runtime, ViewId};

#[doc(hidden)]
pub use jni;
#[doc(hidden)]
pub use nilk_core;

/// Generates the JNI entry points for an app. Use it once, in the crate that
/// builds the `cdylib`:
///
/// ```ignore
/// nilk_android::export_app!(nilk_core::demo::hello);
/// ```
#[macro_export]
macro_rules! export_app {
    ($app:path) => {
        // SAFETY: (no_mangle) the symbol name is unique to this JNI method and
        // its signature matches the Kotlin `external fun` declaration.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeStart<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
            activity: $crate::jni::objects::JObject<'local>,
        ) {
            $crate::start(env, activity, $app);
        }

        // SAFETY: (no_mangle) the symbol name is unique to this JNI method and
        // its signature matches the Kotlin `external fun` declaration.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeStop<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
        ) {
            $crate::stop(env);
        }

        // SAFETY: (no_mangle) the symbol name is unique to this JNI method and
        // its signature matches the Kotlin `external fun` declaration.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkTapListener_nativeOnTap<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
            view_id: $crate::jni::sys::jlong,
        ) {
            $crate::on_tap(env, view_id);
        }
    };
}

const LOG_TAG: &str = "nilk";

/// Persistent per-Activity state. Lives only on the UI thread.
struct State {
    /// Keeps the Activity (our `Context`) alive while we create views.
    activity: GlobalRef,
    views: ViewTable,
    runtime: Runtime,
}

#[derive(Default)]
struct ViewTable {
    refs: HashMap<ViewId, GlobalRef>,
    next_id: u64,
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

/// Implementation of `NilkActivity.nativeStart(activity)`.
#[doc(hidden)]
pub fn start(mut env: JNIEnv<'_>, activity: JObject<'_>, app: AppFn) {
    init_logging();
    nilk_core::ffi_guard("nativeStart", (), || {
        debug_assert_main_thread(&mut env);
        log::info!("nativeStart: Rust is taking over the Activity");

        // Recreated Activity (e.g. rotation) without a nativeStop: drop the
        // stale state first so its GlobalRefs are released.
        STATE.with_borrow_mut(|s| *s = None);

        let activity = env.new_global_ref(&activity);
        let activity = check(&mut env, activity, "new_global_ref(activity)");
        let mut views = ViewTable::default();
        let mut backend = AndroidBackend {
            env: &mut env,
            activity: &activity,
            views: &mut views,
            root: ViewId(0),
        };
        backend.root = backend.create_root();

        let mut runtime = Runtime::new();
        runtime.start(&mut backend, app);

        STATE.with_borrow_mut(|s| {
            *s = Some(State {
                activity,
                views,
                runtime,
            })
        });
    });
}

/// Implementation of `NilkActivity.nativeStop()`.
#[doc(hidden)]
pub fn stop(mut env: JNIEnv<'_>) {
    nilk_core::ffi_guard("nativeStop", (), || {
        debug_assert_main_thread(&mut env);
        let state = STATE.with_borrow_mut(Option::take);
        if let Some(state) = state {
            log::info!(
                "nativeStop: releasing {} view references",
                state.views.refs.len()
            );
            // Dropping `State` drops every GlobalRef (DeleteGlobalRef).
            drop(state);
        }
    });
}

/// Implementation of `NilkTapListener.nativeOnTap(viewId)`.
#[doc(hidden)]
pub fn on_tap(mut env: JNIEnv<'_>, view_id: jlong) {
    nilk_core::ffi_guard("nativeOnTap", (), || {
        debug_assert_main_thread(&mut env);
        let view = ViewId(view_id as u64);
        STATE.with(|cell| {
            // A tap can only arrive between nativeStart and nativeStop, from
            // the UI thread's event loop, so this borrow never overlaps
            // another one. try_borrow_mut turns a violation into a panic
            // that ffi_guard logs instead of UB.
            let mut guard = cell
                .try_borrow_mut()
                .expect("re-entrant call into nilk state");
            let Some(state) = guard.as_mut() else {
                log::warn!("tap on {view:?} after nativeStop; ignoring");
                return;
            };
            let mut backend = AndroidBackend {
                env: &mut env,
                activity: &state.activity,
                views: &mut state.views,
                root: ViewId(0),
            };
            state.runtime.dispatch_tap(&mut backend, view);
        });
    });
}

/// [`Backend`] over JNI. Constructed per FFI call around that call's
/// `JNIEnv`, which makes it `!Send` and short-lived.
struct AndroidBackend<'a, 'local> {
    env: &'a mut JNIEnv<'local>,
    activity: &'a GlobalRef,
    views: &'a mut ViewTable,
    root: ViewId,
}

impl AndroidBackend<'_, '_> {
    fn get(&self, id: ViewId) -> GlobalRef {
        // GlobalRef is an Arc internally; cloning does not create a new JNI ref.
        self.views
            .refs
            .get(&id)
            .unwrap_or_else(|| panic!("unknown view {id:?}"))
            .clone()
    }

    /// Runs `f` inside a JNI local frame so every local reference it creates
    /// is freed on return, then logs-and-panics on any JNI error.
    fn frame<T>(
        &mut self,
        what: &str,
        f: impl FnOnce(&mut JNIEnv<'_>) -> jni::errors::Result<T>,
    ) -> T {
        let result = self.env.with_local_frame(16, |env| f(env));
        check(self.env, result, what)
    }

    /// Root container: a vertical, centred `LinearLayout` set as the
    /// Activity's content view.
    fn create_root(&mut self) -> ViewId {
        let activity = self.activity.clone();
        let root = self.frame("create root", |env| {
            let layout = env.new_object(
                "android/widget/LinearLayout",
                "(Landroid/content/Context;)V",
                &[JValue::Object(activity.as_obj())],
            )?;
            const VERTICAL: i32 = 1;
            const GRAVITY_CENTER: i32 = 17;
            env.call_method(&layout, "setOrientation", "(I)V", &[JValue::Int(VERTICAL)])?;
            env.call_method(
                &layout,
                "setGravity",
                "(I)V",
                &[JValue::Int(GRAVITY_CENTER)],
            )?;
            env.call_method(
                activity.as_obj(),
                "setContentView",
                "(Landroid/view/View;)V",
                &[JValue::Object(&layout)],
            )?;
            env.new_global_ref(&layout)
        });
        self.store(root)
    }

    fn store(&mut self, global: GlobalRef) -> ViewId {
        self.views.next_id += 1;
        let id = ViewId(self.views.next_id);
        self.views.refs.insert(id, global);
        id
    }

    fn create_text_view(&mut self, class: &str, text: &str) -> ViewId {
        let activity = self.activity.clone();
        let global = self.frame("create view", |env| {
            let view = env.new_object(
                class,
                "(Landroid/content/Context;)V",
                &[JValue::Object(activity.as_obj())],
            )?;
            let jtext = env.new_string(text)?;
            env.call_method(
                &view,
                "setText",
                "(Ljava/lang/CharSequence;)V",
                &[JValue::Object(&jtext)],
            )?;
            env.call_method(&view, "setTextSize", "(F)V", &[JValue::Float(24.0)])?;
            const GRAVITY_CENTER: i32 = 17;
            env.call_method(&view, "setGravity", "(I)V", &[JValue::Int(GRAVITY_CENTER)])?;
            env.new_global_ref(&view)
        });
        self.store(global)
    }
}

impl Backend for AndroidBackend<'_, '_> {
    fn root(&self) -> ViewId {
        self.root
    }

    fn create_label(&mut self, text: &str) -> ViewId {
        self.create_text_view("android/widget/TextView", text)
    }

    fn create_button(&mut self, title: &str) -> ViewId {
        self.create_text_view("android/widget/Button", title)
    }

    fn set_text(&mut self, view: ViewId, text: &str) {
        let view = self.get(view);
        self.frame("set_text", |env| {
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

    fn add_child(&mut self, parent: ViewId, child: ViewId) {
        let (parent, child) = (self.get(parent), self.get(child));
        self.frame("add_child", |env| {
            env.call_method(
                parent.as_obj(),
                "addView",
                "(Landroid/view/View;)V",
                &[JValue::Object(child.as_obj())],
            )?;
            Ok(())
        });
    }

    fn on_tap(&mut self, view: ViewId) {
        let target = self.get(view);
        self.frame("on_tap", |env| {
            // The listener only carries the ViewId; the view retains it, so
            // no GlobalRef is needed on our side.
            let listener = env.new_object(
                "dev/nilk/NilkTapListener",
                "(J)V",
                &[JValue::Long(view.0 as jlong)],
            )?;
            env.call_method(
                target.as_obj(),
                "setOnClickListener",
                "(Landroid/view/View$OnClickListener;)V",
                &[JValue::Object(&listener)],
            )?;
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
