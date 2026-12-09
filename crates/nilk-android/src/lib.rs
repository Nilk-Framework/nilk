//! Android backend for Nilk.
//!
//! # FFI surface
//! [`export_app!`] generates the JNI entry points in the app's `cdylib`:
//!
//! | Kotlin                                       | Rust            |
//! |----------------------------------------------|-----------------|
//! | `NilkActivity.nativeStart(activity, w, h, d)`| [`start`]       |
//! | `NilkActivity.nativeResize(w, h, d, l,t,r,b)`| [`resize`]      |
//! | `NilkActivity.nativeRemeasure()`             | [`remeasure`]   |
//! | `NilkActivity.nativeFlush()`                 | [`flush`]       |
//! | `NilkActivity.nativeBack()`                  | [`back`]        |
//! | `NilkActivity.nativeOpenUrl(url)`            | [`open_url`]    |
//! | `NilkActivity.nativeStop()`                  | [`stop`]        |
//! | `NilkEvents.nativeEvent(node, kind, a..d, s)`| [`on_event`]    |
//!
//! Every native event (presses, gestures, text edits, scrolls, image
//! loads) arrives through `nativeEvent`; [`on_event`] documents the kinds.
//! Kotlin never calls into Rust while Rust is running: an event raised
//! meanwhile is posted to the main looper (`NilkEvents.inRust`).
//!
//! Rust calls back into Kotlin to construct and update views
//! (`NilkWidgets.create` / `setProp` / `listen` / `insert` ...), to measure
//! text and controls (`NilkView.measureText` / `measure`), to set frames
//! (`NilkView.setFrames`, one call per layout pass), and to request a flush
//! (`NilkActivity.requestFlush()`, which posts `nativeFlush` to the main
//! `Handler`).
//!
//! # Layout
//! Containers are `NilkView`s, which place children at the frames Rust
//! sends (in dp; converted to pixels in Kotlin). The root `NilkView` calls
//! `nativeResize` from its `onMeasure`; Rust lays out synchronously, so the
//! first frame drawn is laid out.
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

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use jni::JNIEnv;
use jni::objects::{
    GlobalRef, JByteBuffer, JClass, JLongArray, JObject, JStaticMethodID, JString, JValue,
};
use jni::signature::{Primitive, ReturnType};
use jni::sys::{jfloat, jint, jlong};
use nilk_core::commands::CommandBuffer;
use nilk_core::{
    Backend, BoxDecoration, BoxShape, DragEvent, EdgeInsets, Event, EventKind, FontStyle, NodeId,
    NodeKind, Offset, PressEvent, PropValue, Rect, ScrollEvent, Size, StyleProp, TapEvent,
    TextAlign, TextDecoration, TextLayout, TextOverflow, TextStyle, Transition, VirtualDom, Widget,
    WindowMetrics,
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
        // Kotlin `external fun nativeStart(activity: Activity, widthDp:
        // Float, heightDp: Float, density: Float)`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeStart<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
            activity: $crate::jni::objects::JObject<'local>,
            width: $crate::jni::sys::jfloat,
            height: $crate::jni::sys::jfloat,
            density: $crate::jni::sys::jfloat,
        ) {
            $crate::start(env, activity, width, height, density, <$app>::new());
        }

        // SAFETY: (no_mangle) unique JNI symbol; matches `nativeResize(
        // widthDp: Float, heightDp: Float, density: Float, left: Float,
        // top: Float, right: Float, bottom: Float)`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeResize<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
            width: $crate::jni::sys::jfloat,
            height: $crate::jni::sys::jfloat,
            density: $crate::jni::sys::jfloat,
            left: $crate::jni::sys::jfloat,
            top: $crate::jni::sys::jfloat,
            right: $crate::jni::sys::jfloat,
            bottom: $crate::jni::sys::jfloat,
        ) {
            $crate::resize(env, width, height, density, [left, top, right, bottom]);
        }

        // SAFETY: (no_mangle) unique JNI symbol; matches `nativeRemeasure()`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeRemeasure<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
        ) {
            $crate::remeasure(env);
        }

        // SAFETY: (no_mangle) unique JNI symbol; matches `nativeFlush()`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeFlush<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
        ) {
            $crate::flush(env);
        }

        // SAFETY: (no_mangle) unique JNI symbol; matches
        // `nativeBack(): Boolean`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeBack<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
        ) -> $crate::jni::sys::jboolean {
            $crate::back(env).into()
        }

        // SAFETY: (no_mangle) unique JNI symbol; matches
        // `nativeOpenUrl(url: String)`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeOpenUrl<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
            url: $crate::jni::objects::JString<'local>,
        ) {
            $crate::open_url(env, url);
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
        // `nativeAppState(state: Int)`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeAppState<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
            state: $crate::jni::sys::jint,
        ) {
            $crate::app_state(env, state);
        }

        // SAFETY: (no_mangle) unique JNI symbol; matches
        // `nativeMemoryWarning()`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeMemoryWarning<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
        ) {
            $crate::memory_warning(env);
        }

        // SAFETY: (no_mangle) unique JNI symbol; matches
        // `nativeSaveState(): ByteArray?`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeSaveState<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
        ) -> $crate::jni::sys::jbyteArray {
            $crate::save_state(env)
        }

        // SAFETY: (no_mangle) unique JNI symbol; matches
        // `nativeRestoreState(saved: ByteArray)`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeRestoreState<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
            saved: $crate::jni::objects::JByteArray<'local>,
        ) {
            $crate::restore_state(env, saved);
        }

        // SAFETY: (no_mangle) unique JNI symbol; matches the static
        // `NilkPlugins.nativeReply(id: Long, ok: Boolean, payload: ByteArray)`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkPlugins_nativeReply<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _class: $crate::jni::objects::JClass<'local>,
            id: $crate::jni::sys::jlong,
            ok: $crate::jni::sys::jboolean,
            payload: $crate::jni::objects::JByteArray<'local>,
        ) {
            $crate::plugin_reply(env, id, ok, payload);
        }

        // SAFETY: (no_mangle) unique JNI symbol; matches the static
        // `NilkPlugins.nativeEmit(channel: String, event: String, payload:
        // ByteArray)`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkPlugins_nativeEmit<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _class: $crate::jni::objects::JClass<'local>,
            channel: $crate::jni::objects::JString<'local>,
            event: $crate::jni::objects::JString<'local>,
            payload: $crate::jni::objects::JByteArray<'local>,
        ) {
            $crate::plugin_emit(env, channel, event, payload);
        }

        // SAFETY: (no_mangle) unique JNI symbol; matches the static
        // `NilkEvents.nativeEvent(node: Long, kind: Int, a: Float, b: Float,
        // c: Float, d: Float, text: String?)`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkEvents_nativeEvent<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _class: $crate::jni::objects::JClass<'local>,
            node: $crate::jni::sys::jlong,
            kind: $crate::jni::sys::jint,
            a: $crate::jni::sys::jfloat,
            b: $crate::jni::sys::jfloat,
            c: $crate::jni::sys::jfloat,
            d: $crate::jni::sys::jfloat,
            text: $crate::jni::objects::JString<'local>,
        ) {
            $crate::on_event(env, node, kind, [a, b, c, d], text);
        }

        // Kotlin `external fun nativeEvents(events: ByteBuffer, length: Int,
        // count: Int)`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkEvents_nativeEvents<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _class: $crate::jni::objects::JClass<'local>,
            events: $crate::jni::objects::JByteBuffer<'local>,
            length: $crate::jni::sys::jint,
            count: $crate::jni::sys::jint,
        ) {
            $crate::on_events(env, events, length, count);
        }
    };
}

const LOG_TAG: &str = "nilk";

/// Per-Activity state. Lives only on the UI thread.
struct State {
    activity: GlobalRef,
    /// The views, for the per-call bridge (`legacy`); with command buffers
    /// they live in `NilkCommands` instead.
    nodes: HashMap<NodeId, GlobalRef>,
    dom: VirtualDom,
    /// Changes not yet sent, and the prop names `NilkCommands` knows.
    commands: CommandBuffer,
    /// The per-call bridge: one JNI call per change, as before command
    /// buffers. Chosen at launch with the intent extra
    /// [`LEGACY_BRIDGE_EXTRA`], to compare the two; to be removed.
    legacy: bool,
    jni: Jni,
}

/// The intent extra (boolean) that selects the per-call bridge.
const LEGACY_BRIDGE_EXTRA: &str = "dev.nilk.legacyBridge";

/// Classes and method ids of the calls made on every flush, looked up once
/// (`find_class` must run on the UI thread, which has the app's class
/// loader).
struct Jni {
    commands: GlobalRef,
    apply: JStaticMethodID,
    measure_texts: JStaticMethodID,
    measure_node: JStaticMethodID,
    screen_insets: JStaticMethodID,
    reset: JStaticMethodID,
}

impl Jni {
    fn new(env: &mut JNIEnv<'_>) -> jni::errors::Result<Jni> {
        let class = env.find_class("dev/nilk/NilkCommands")?;
        Ok(Jni {
            apply: env.get_static_method_id(
                &class,
                "apply",
                "(Ldev/nilk/NilkActivity;Ljava/nio/ByteBuffer;I)V",
            )?,
            measure_texts: env.get_static_method_id(
                &class,
                "measureTexts",
                "(Landroid/content/Context;Ljava/nio/ByteBuffer;II)[J",
            )?,
            measure_node: env.get_static_method_id(&class, "measureNode", "(JF)J")?,
            screen_insets: env.get_static_method_id(&class, "screenInsets", "(JFF)[F")?,
            reset: env.get_static_method_id(&class, "reset", "()V")?,
            commands: env.new_global_ref(class)?,
        })
    }

    fn class(&self) -> &JClass<'static> {
        <&JClass>::from(self.commands.as_obj())
    }
}

/// Whether the activity was launched with [`LEGACY_BRIDGE_EXTRA`].
fn launched_with_legacy_bridge(env: &mut JNIEnv<'_>, activity: &JObject<'_>) -> bool {
    let read = env.with_local_frame(8, |env| -> jni::errors::Result<bool> {
        let intent = env
            .call_method(activity, "getIntent", "()Landroid/content/Intent;", &[])?
            .l()?;
        if intent.is_null() {
            return Ok(false);
        }
        let name = env.new_string(LEGACY_BRIDGE_EXTRA)?;
        env.call_method(
            &intent,
            "getBooleanExtra",
            "(Ljava/lang/String;Z)Z",
            &[JValue::Object(&name), JValue::Bool(0)],
        )?
        .z()
    });
    check(env, read, "getBooleanExtra")
}

thread_local! {
    // The initializer is already `const`; clippy 1.100 still flags it here.
    #[allow(clippy::missing_const_for_thread_local)]
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    /// Saved state from `nativeRestoreState`, for the next `nativeStart`.
    #[allow(clippy::missing_const_for_thread_local)]
    static RESTORE: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
    /// The deep link that starts the app, from `nativeOpenUrl` before
    /// `nativeStart`.
    #[allow(clippy::missing_const_for_thread_local)]
    static LINK: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The window's unsafe area (left, top, right, bottom in dp), for
    /// screens' headers and tab bars.
    #[allow(clippy::missing_const_for_thread_local)]
    static SAFE_AREA: Cell<[f32; 4]> = const { Cell::new([0.0; 4]) };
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
fn with_state(env: &mut JNIEnv<'_>, what: &str, f: impl FnOnce(&mut VirtualDom, &mut dyn Backend)) {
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
            commands,
            legacy,
            jni,
        }) = guard.as_mut()
        else {
            log::warn!("{what} after nativeStop; ignoring");
            return;
        };
        let mut backend = AndroidBackend {
            env,
            activity,
            nodes,
            jni,
            legacy: *legacy,
        };
        if *legacy {
            f(dom, &mut backend);
        } else {
            // Every change of this call goes out in one JNI call.
            let mut batched = commands.batch(&mut backend);
            f(dom, &mut batched);
            batched.flush();
        }
    });
}

/// `insets`: the system bars and display cutout, left, top, right, bottom
/// in dp.
fn metrics(width: jfloat, height: jfloat, density: jfloat, insets: [jfloat; 4]) -> WindowMetrics {
    let [left, top, right, bottom] = insets;
    WindowMetrics {
        size: Size { width, height },
        scale: density,
        safe_area: EdgeInsets::only(left, top, right, bottom),
    }
}

/// Implementation of `NilkActivity.nativeStart(activity, w, h, density)`.
#[doc(hidden)]
pub fn start(
    mut env: JNIEnv<'_>,
    activity: JObject<'_>,
    width: jfloat,
    height: jfloat,
    density: jfloat,
    root: impl Into<Widget>,
) {
    init_logging();
    nilk_core::ffi_guard("nativeStart", (), || {
        debug_assert_main_thread(&mut env);
        log::info!("nativeStart: mounting app");
        // A recreated Activity without nativeStop: drop the stale state
        // (and its VirtualDom) first.
        STATE.with_borrow_mut(|s| *s = None);

        install_plugin_hub(&mut env);
        let legacy = launched_with_legacy_bridge(&mut env, &activity);
        log::info!(
            "bridge: {}",
            if legacy {
                "one JNI call per change (legacy)"
            } else {
                "command buffers"
            }
        );
        let jni = Jni::new(&mut env);
        let jni = check(&mut env, jni, "NilkCommands method ids");
        let activity = env.new_global_ref(&activity);
        let activity = check(&mut env, activity, "new_global_ref(activity)");
        STATE.with_borrow_mut(|s| {
            *s = Some(State {
                activity,
                nodes: HashMap::new(),
                dom: VirtualDom::new(root),
                commands: CommandBuffer::new(),
                legacy,
                jni,
            })
        });
        with_state(&mut env, "nativeStart", |dom, b| {
            dom.set_window(b, metrics(width, height, density, [0.0; 4]));
            if let Some(saved) = RESTORE.with_borrow_mut(Option::take) {
                dom.restore_state(&saved);
            }
            if let Some(url) = LINK.with_borrow_mut(Option::take) {
                dom.open_url(b, &url);
            }
            dom.rebuild(b);
        });
    });
}

/// Implementation of `NilkActivity.nativeResize(w, h, density, insets..)`,
/// called by the root view's `onMeasure` (or when the window insets
/// change): lays out synchronously for the new size.
#[doc(hidden)]
pub fn resize(
    mut env: JNIEnv<'_>,
    width: jfloat,
    height: jfloat,
    density: jfloat,
    insets: [jfloat; 4],
) {
    nilk_core::ffi_guard("nativeResize", (), || {
        debug_assert_main_thread(&mut env);
        SAFE_AREA.set(insets);
        with_state(&mut env, "nativeResize", |dom, b| {
            log::debug!("nativeResize: {width}x{height} @{density} insets {insets:?}");
            dom.set_window(b, metrics(width, height, density, insets));
            dom.flush(b);
        });
    });
}

/// Implementation of `NilkActivity.nativeRemeasure()`: text may render
/// differently now (views attached to the window, font scale changed).
#[doc(hidden)]
pub fn remeasure(mut env: JNIEnv<'_>) {
    nilk_core::ffi_guard("nativeRemeasure", (), || {
        debug_assert_main_thread(&mut env);
        with_state(&mut env, "nativeRemeasure", |dom, b| dom.remeasure(b));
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

/// Implementation of `NilkActivity.nativeBack()`: `true` if the app
/// handled the back button (a navigator popped).
#[doc(hidden)]
pub fn back(mut env: JNIEnv<'_>) -> bool {
    nilk_core::ffi_guard("nativeBack", false, || {
        debug_assert_main_thread(&mut env);
        let mut handled = false;
        with_state(&mut env, "nativeBack", |dom, b| {
            handled = dom.back(b);
            // Show the pop now, not on the next frame.
            dom.flush(b);
        });
        handled
    })
}

/// Implementation of `NilkActivity.nativeOpenUrl(url)`: the app was opened
/// with a deep link. Before `nativeStart`, the link is kept for the first
/// render.
#[doc(hidden)]
pub fn open_url(mut env: JNIEnv<'_>, url: JString<'_>) {
    nilk_core::ffi_guard("nativeOpenUrl", (), || {
        debug_assert_main_thread(&mut env);
        let url = env.get_string(&url);
        let url = String::from(check(&mut env, url, "get_string(url)"));
        log::info!("nativeOpenUrl: {url}");
        if STATE.with_borrow(Option::is_none) {
            LINK.with_borrow_mut(|l| *l = Some(url));
            return;
        }
        with_state(&mut env, "nativeOpenUrl", |dom, b| dom.open_url(b, &url));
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
            // Let go of the views `NilkCommands` holds for this activity.
            // SAFETY: `reset` is `()V`, looked up on this class.
            let reset = unsafe {
                env.call_static_method_unchecked(
                    state.jni.class(),
                    state.jni.reset,
                    ReturnType::Primitive(Primitive::Void),
                    &[],
                )
            };
            check(&mut env, reset, "NilkCommands.reset");
        }
    });
}

/// Implementation of `NilkActivity.nativeAppState(state)`: 0 active, 1
/// inactive, 2 background.
#[doc(hidden)]
pub fn app_state(mut env: JNIEnv<'_>, state: jint) {
    nilk_core::ffi_guard("nativeAppState", (), || {
        debug_assert_main_thread(&mut env);
        let state = match state {
            0 => nilk_core::AppState::Active,
            1 => nilk_core::AppState::Inactive,
            _ => nilk_core::AppState::Background,
        };
        with_state(&mut env, "nativeAppState", |dom, b| {
            dom.set_app_state(b, state);
            // Render the change now: in the background no frame may come.
            dom.flush(b);
        });
    });
}

/// Implementation of `NilkActivity.nativeMemoryWarning()`.
#[doc(hidden)]
pub fn memory_warning(mut env: JNIEnv<'_>) {
    nilk_core::ffi_guard("nativeMemoryWarning", (), || {
        debug_assert_main_thread(&mut env);
        with_state(&mut env, "nativeMemoryWarning", |dom, b| {
            dom.memory_warning(b)
        });
    });
}

/// Implementation of `NilkActivity.nativeSaveState()`: the saved signals,
/// or null if there are none.
#[doc(hidden)]
pub fn save_state(mut env: JNIEnv<'_>) -> jni::sys::jbyteArray {
    nilk_core::ffi_guard("nativeSaveState", std::ptr::null_mut(), || {
        debug_assert_main_thread(&mut env);
        let mut saved = Vec::new();
        with_state(&mut env, "nativeSaveState", |dom, _| {
            saved = dom.save_state()
        });
        if saved.is_empty() {
            return std::ptr::null_mut();
        }
        match env.byte_array_from_slice(&saved) {
            Ok(array) => array.into_raw(),
            Err(e) => {
                log::error!("nativeSaveState: {e}");
                let _ = env.exception_clear();
                std::ptr::null_mut()
            }
        }
    })
}

/// Implementation of `NilkActivity.nativeRestoreState(saved)`, called
/// before `nativeStart` when the activity is recreated.
#[doc(hidden)]
pub fn restore_state(mut env: JNIEnv<'_>, saved: jni::objects::JByteArray<'_>) {
    nilk_core::ffi_guard("nativeRestoreState", (), || {
        debug_assert_main_thread(&mut env);
        match env.convert_byte_array(&saved) {
            Ok(bytes) => RESTORE.with_borrow_mut(|r| *r = Some(bytes)),
            Err(e) => {
                log::error!("nativeRestoreState: {e}");
                let _ = env.exception_clear();
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Plugins

/// Calls `NilkPlugins.invoke` (Kotlin), which runs the plugin on the main
/// thread.
struct AndroidNative {
    vm: jni::JavaVM,
    /// `dev.nilk.NilkPlugins`, looked up on the main thread: other threads
    /// can't find app classes by name.
    class: GlobalRef,
}

impl nilk_core::plugin::Native for AndroidNative {
    fn call(
        &self,
        hub: &std::sync::Arc<nilk_core::plugin::Hub>,
        request: nilk_core::plugin::Request,
    ) {
        let fail = |message: String| {
            log::error!(
                "plugin call {}.{}: {message}",
                request.channel,
                request.method
            );
            if request.id != 0 {
                hub.reply(
                    request.id,
                    Err(nilk_core::plugin::PluginError::new("exception", message)),
                );
            }
        };
        let mut env = match self.vm.attach_current_thread_permanently() {
            Ok(env) => env,
            Err(e) => return fail(e.to_string()),
        };
        let result = (|| -> jni::errors::Result<()> {
            let channel = env.new_string(&request.channel)?;
            let method = env.new_string(&request.method)?;
            let args = env.byte_array_from_slice(&request.args)?;
            env.call_static_method(
                &self.class,
                "invoke",
                "(Ljava/lang/String;Ljava/lang/String;J[B)V",
                &[
                    (&channel).into(),
                    (&method).into(),
                    jni::objects::JValue::Long(request.id as i64),
                    (&args).into(),
                ],
            )?;
            env.delete_local_ref(channel)?;
            env.delete_local_ref(method)?;
            env.delete_local_ref(args)?;
            Ok(())
        })();
        if let Err(e) = result {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
            fail(e.to_string());
        }
    }
}

/// Sets up the plugin hub, once per process.
fn install_plugin_hub(env: &mut JNIEnv<'_>) {
    if nilk_core::plugin::global_hub().is_some() {
        return;
    }
    let setup = (|| -> jni::errors::Result<AndroidNative> {
        let class = env.find_class("dev/nilk/NilkPlugins")?;
        Ok(AndroidNative {
            vm: env.get_java_vm()?,
            class: env.new_global_ref(class)?,
        })
    })();
    match setup {
        Ok(native) => nilk_core::plugin::set_global_hub(Some(nilk_core::plugin::Hub::new(native))),
        Err(e) => {
            let _ = env.exception_clear();
            log::error!("plugins are unavailable: {e}");
        }
    }
}

/// Implementation of `NilkPlugins.nativeReply(id, ok, payload)`: any
/// thread.
#[doc(hidden)]
pub fn plugin_reply(
    env: JNIEnv<'_>,
    id: jlong,
    ok: jni::sys::jboolean,
    payload: jni::objects::JByteArray<'_>,
) {
    nilk_core::ffi_guard("nativeReply", (), || {
        let Some(hub) = nilk_core::plugin::global_hub() else {
            return;
        };
        let bytes = env.convert_byte_array(&payload).unwrap_or_default();
        let result = if ok != 0 {
            Ok(bytes)
        } else {
            let (code, message): (String, String) = nilk_core::plugin::decode(&bytes)
                .unwrap_or_else(|e| ("exception".into(), format!("unreadable error: {e}")));
            Err(nilk_core::plugin::PluginError::new(code, message))
        };
        hub.reply(id as u64, result);
    });
}

/// Implementation of `NilkPlugins.nativeEmit(channel, event, payload)`:
/// any thread.
#[doc(hidden)]
pub fn plugin_emit(
    mut env: JNIEnv<'_>,
    channel: JString<'_>,
    event: JString<'_>,
    payload: jni::objects::JByteArray<'_>,
) {
    nilk_core::ffi_guard("nativeEmit", (), || {
        let Some(hub) = nilk_core::plugin::global_hub() else {
            return;
        };
        let channel: String = env.get_string(&channel).map(Into::into).unwrap_or_default();
        let event: String = env.get_string(&event).map(Into::into).unwrap_or_default();
        let bytes = env.convert_byte_array(&payload).unwrap_or_default();
        hub.emit(&channel, &event, bytes);
    });
}

// Event kinds, as `NilkEvents` sends them.
const EVENT_PRESS: jint = 0;
const EVENT_TAP: jint = 1;
const EVENT_DOUBLE_TAP: jint = 2;
const EVENT_LONG_PRESS: jint = 3;
const EVENT_PAN_START: jint = 4;
const EVENT_PAN_UPDATE: jint = 5;
const EVENT_PAN_END: jint = 6;
const EVENT_TEXT_CHANGED: jint = 7;
const EVENT_TEXT_SUBMITTED: jint = 8;
const EVENT_SCROLL: jint = 9;
const EVENT_IMAGE_LOADED: jint = 10;
const EVENT_IMAGE_FAILED: jint = 11;
const EVENT_TAB_SELECTED: jint = 12;
const EVENT_NAVIGATOR_POPPED: jint = 13;

/// The code `NilkWidgets.listen` and `NilkEvents` use for `kind`.
fn event_code(kind: EventKind) -> Option<jint> {
    Some(match kind {
        EventKind::Press => EVENT_PRESS,
        EventKind::Tap => EVENT_TAP,
        EventKind::DoubleTap => EVENT_DOUBLE_TAP,
        EventKind::LongPress => EVENT_LONG_PRESS,
        EventKind::PanStart => EVENT_PAN_START,
        EventKind::PanUpdate => EVENT_PAN_UPDATE,
        EventKind::PanEnd => EVENT_PAN_END,
        EventKind::TextChanged => EVENT_TEXT_CHANGED,
        EventKind::TextSubmitted => EVENT_TEXT_SUBMITTED,
        EventKind::Scroll => EVENT_SCROLL,
        EventKind::ImageLoad => EVENT_IMAGE_LOADED,
        EventKind::TabSelect => EVENT_TAB_SELECTED,
        EventKind::NavigatorPop => EVENT_NAVIGATOR_POPPED,
        _ => return None,
    })
}

/// Decodes a `nativeEvent`. Lengths are in dp.
///
/// | kind | event | a, b | c, d | text |
/// |------|-------|------|------|------|
/// | 0 | press | | | |
/// | 1-3 | tap, double tap, long press | position | | |
/// | 4 | pan start | position | | |
/// | 5 | pan update | position | delta | |
/// | 6 | pan end | position | velocity (dp/s) | |
/// | 7, 8 | text changed, submitted | | | the text |
/// | 9 | scroll | offset, largest offset | | |
/// | 10 | image loaded | size (image pixels) | | |
/// | 11 | image failed | | | the error |
/// | 12 | tab selected | index | | |
/// | 13 | navigator popped | screens left | | |
fn decode_event(kind: jint, [a, b, c, d]: [f32; 4], text: Option<String>) -> Option<Event> {
    let at = Offset { dx: a, dy: b };
    let cd = Offset { dx: c, dy: d };
    let tap = TapEvent { local_position: at };
    let drag = |delta, velocity| DragEvent {
        local_position: at,
        delta,
        velocity,
    };
    Some(match kind {
        EVENT_PRESS => Event::Press(PressEvent),
        EVENT_TAP => Event::Tap(tap),
        EVENT_DOUBLE_TAP => Event::DoubleTap(tap),
        EVENT_LONG_PRESS => Event::LongPress(tap),
        EVENT_PAN_START => Event::PanStart(drag(Offset::ZERO, Offset::ZERO)),
        EVENT_PAN_UPDATE => Event::PanUpdate(drag(cd, Offset::ZERO)),
        EVENT_PAN_END => Event::PanEnd(drag(Offset::ZERO, cd)),
        EVENT_TEXT_CHANGED => Event::TextChanged(text.unwrap_or_default()),
        EVENT_TEXT_SUBMITTED => Event::TextSubmitted(text.unwrap_or_default()),
        EVENT_SCROLL => Event::Scroll(ScrollEvent {
            offset: a,
            max_scroll_extent: b,
        }),
        EVENT_IMAGE_LOADED => Event::ImageLoaded(Size::new(a, b)),
        EVENT_IMAGE_FAILED => Event::ImageFailed(text.unwrap_or_default()),
        EVENT_TAB_SELECTED => Event::TabSelected(a as usize),
        EVENT_NAVIGATOR_POPPED => Event::NavigatorPopped(a as usize),
        _ => return None,
    })
}

/// Implementation of `NilkEvents.nativeEvent(node, kind, a, b, c, d,
/// text)`: see [`decode_event`] for the kinds.
#[doc(hidden)]
pub fn on_event(mut env: JNIEnv<'_>, node: jlong, kind: jint, abcd: [f32; 4], text: JString<'_>) {
    nilk_core::ffi_guard("nativeEvent", (), || {
        debug_assert_main_thread(&mut env);
        let text = if text.is_null() {
            None
        } else {
            let s = env.get_string(&text);
            Some(String::from(check(&mut env, s, "get_string(event text)")))
        };
        let Some(event) = decode_event(kind, abcd, text) else {
            log::warn!("unknown native event kind {kind}");
            return;
        };
        let node = NodeId(node as u64);
        with_state(&mut env, "nativeEvent", |dom, b| {
            dom.handle_event(b, node, event);
        });
    });
}

/// The events `NilkEvents` queued (its `queue` documents the layout),
/// handled in order; their changes go out together.
#[doc(hidden)]
pub fn on_events(mut env: JNIEnv<'_>, events: JByteBuffer<'_>, length: jint, count: jint) {
    nilk_core::ffi_guard("nativeEvents", (), || {
        debug_assert_main_thread(&mut env);
        let address = env.get_direct_buffer_address(&events);
        let address = check(&mut env, address, "get_direct_buffer_address(events)");
        let length = usize::try_from(length).unwrap_or(0);
        if address.is_null() || length == 0 {
            return;
        }
        // SAFETY: `NilkEvents.drain` passes a direct buffer holding at
        // least `length` bytes and writes nothing to it until this call
        // returns (new events go to its other buffer); the slice is not
        // used after the decoding below.
        let bytes = unsafe { std::slice::from_raw_parts(address.cast_const(), length) };
        let decoded = decode_events(bytes, count);
        with_state(&mut env, "nativeEvents", |dom, b| {
            for (node, event) in decoded {
                dom.handle_event(b, node, event);
            }
        });
    });
}

/// The events of a `nativeEvents` batch that Nilk knows.
fn decode_events(bytes: &[u8], count: jint) -> Vec<(NodeId, Event)> {
    let count = usize::try_from(count).unwrap_or(0);
    let raw = nilk_core::commands::decode_events(bytes, count);
    if raw.len() < count {
        log::warn!("malformed event batch");
    }
    raw.into_iter()
        .filter_map(|e| match decode_event(e.kind, e.abcd, e.text) {
            Some(event) => Some((e.node, event)),
            None => {
                log::warn!("unknown native event kind {}", e.kind);
                None
            }
        })
        .collect()
}

/// [`Backend`] over JNI, constructed per call around that call's `JNIEnv`.
struct AndroidBackend<'a, 'local> {
    env: &'a mut JNIEnv<'local>,
    activity: &'a GlobalRef,
    nodes: &'a mut HashMap<NodeId, GlobalRef>,
    jni: &'a Jni,
    /// One JNI call per change; otherwise changes arrive in
    /// `apply_commands` and the views live in `NilkCommands`.
    legacy: bool,
}

const NILK_VIEW: &str = "dev/nilk/NilkView";
const NILK_WIDGETS: &str = "dev/nilk/NilkWidgets";
const NILK_NAV: &str = "dev/nilk/NilkNav";

/// Unpacks two `f32`s packed into a `long` by `NilkView` (width high).
/// `d` as `NilkView.setDecoration` takes it (empty arrays: paint nothing).
///
/// Ints: flags (1 color, 2 gradient, 4 border, 8 radius, 16 circle), color,
/// gradient color count, shadow count, the border colors (top, right,
/// bottom, left), the gradient colors, the shadow colors.
///
/// Floats: the radii (top left, top right, bottom right, bottom left), the
/// border widths (top, right, bottom, left), the gradient's begin x, y and
/// end x, y, its stops, then dx, dy, blur, spread per shadow.
fn encode_decoration(d: &BoxDecoration) -> (Vec<i32>, Vec<f32>) {
    if d.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut flags = 0;
    for (bit, on) in [
        (1, d.color.is_some()),
        (2, d.gradient.is_some()),
        (4, d.border.is_some()),
        (8, d.border_radius.is_some()),
        (16, d.shape == BoxShape::Circle),
    ] {
        if on {
            flags |= bit;
        }
    }
    let border = d.border.unwrap_or_default();
    let sides = [border.top, border.right, border.bottom, border.left];
    let colors: &[nilk_core::Color] = d.gradient.as_ref().map_or(&[], |g| &g.colors);

    let mut ints = vec![
        flags,
        d.color.map_or(0, |c| c.0 as i32),
        colors.len() as i32,
        d.box_shadow.len() as i32,
    ];
    ints.extend(sides.iter().map(|s| s.color.0 as i32));
    ints.extend(colors.iter().map(|c| c.0 as i32));
    ints.extend(d.box_shadow.iter().map(|s| s.color.0 as i32));

    let r = d.border_radius.unwrap_or_default();
    let mut floats = vec![r.top_left, r.top_right, r.bottom_right, r.bottom_left];
    floats.extend(sides.iter().map(|s| s.width));
    match &d.gradient {
        Some(g) => {
            floats.extend([g.begin.x, g.begin.y, g.end.x, g.end.y]);
            floats.extend(g.resolved_stops());
        }
        None => floats.extend([0.0; 4]),
    }
    for s in &d.box_shadow {
        floats.extend([s.offset.dx, s.offset.dy, s.blur_radius, s.spread_radius]);
    }
    (ints, floats)
}

/// Ints per style in [`text_args`].
const STYLE_INTS: usize = 8;

/// `layout` as the arguments `NilkView.applyText`/`measureText` take:
/// - the runs' texts;
/// - the font family of each style (paragraph first, then each run's
///   effective style), `null` when unset;
/// - those styles, [`STYLE_INTS`] ints each (see [`encode_style`]);
/// - the paragraph options: align, max lines (0: none), overflow, soft wrap.
fn text_args<'l>(
    env: &mut JNIEnv<'l>,
    layout: &TextLayout,
) -> jni::errors::Result<[JObject<'l>; 4]> {
    let n = layout.runs.len() as i32;
    let runs = env.new_object_array(n, "java/lang/String", JObject::null())?;
    for (i, run) in layout.runs.iter().enumerate() {
        nilk_core::stats::native_bytes(run.text.len());
        let s = env.new_string(&run.text)?;
        env.set_object_array_element(&runs, i as i32, &s)?;
        env.delete_local_ref(s)?;
    }
    let families = env.new_object_array(n + 1, "java/lang/String", JObject::null())?;
    let mut styles = Vec::with_capacity((layout.runs.len() + 1) * STYLE_INTS);
    let all = std::iter::once(layout.style.clone())
        .chain(layout.runs.iter().map(|r| layout.run_style(r)));
    for (i, style) in all.enumerate() {
        styles.extend(encode_style(&style));
        if let Some(family) = &style.font_family {
            let s = env.new_string(family)?;
            env.set_object_array_element(&families, i as i32, &s)?;
            env.delete_local_ref(s)?;
        }
    }
    nilk_core::stats::native_bytes(styles.len() * 4);
    let jstyles = env.new_int_array(styles.len() as i32)?;
    env.set_int_array_region(&jstyles, 0, &styles)?;
    let align = match layout.align {
        TextAlign::Left => 0,
        TextAlign::Right => 1,
        TextAlign::Center => 2,
        TextAlign::Justify => 3,
        TextAlign::Start => 4,
        TextAlign::End => 5,
    };
    let overflow = match layout.overflow {
        TextOverflow::Clip => 0,
        TextOverflow::Ellipsis => 1,
        TextOverflow::Visible => 2,
    };
    let params = [
        align,
        layout
            .max_lines
            .map_or(0, |n| n.min(i32::MAX as u32) as i32),
        overflow,
        layout.soft_wrap as i32,
    ];
    nilk_core::stats::native_bytes(params.len() * 4);
    let jparams = env.new_int_array(params.len() as i32)?;
    env.set_int_array_region(&jparams, 0, &params)?;
    Ok([runs.into(), families.into(), jstyles.into(), jparams.into()])
}

/// A style as `[mask, color, size, weight, italic, letter spacing, height,
/// decoration]`: mask bit `1 << k` says field `k + 1` is set; floats are
/// their bits; decoration is 0 none, 1 underline, 2 line-through.
fn encode_style(s: &TextStyle) -> [i32; STYLE_INTS] {
    let mut out = [0; STYLE_INTS];
    let mut set = |k: usize, v: Option<i32>| {
        if let Some(v) = v {
            out[0] |= 1 << k;
            out[k + 1] = v;
        }
    };
    let bits = |v: Option<f32>| v.map(|f| f.to_bits() as i32);
    set(0, s.color.map(|c| c.0 as i32));
    set(1, bits(s.font_size));
    set(2, s.font_weight.map(|w| i32::from(w.0)));
    set(3, s.font_style.map(|f| (f == FontStyle::Italic) as i32));
    set(4, bits(s.letter_spacing));
    set(5, bits(s.height));
    set(
        6,
        s.decoration.map(|d| match d {
            TextDecoration::None => 0,
            TextDecoration::Underline => 1,
            TextDecoration::LineThrough => 2,
        }),
    );
    out
}

fn unpack_size(v: jlong) -> Size {
    Size {
        width: f32::from_bits((v as u64 >> 32) as u32),
        height: f32::from_bits(v as u64 as u32),
    }
}

/// `NilkView` takes a negative width for "no limit".
fn max_width_arg(max_width: Option<f32>) -> JValue<'static, 'static> {
    JValue::Float(max_width.unwrap_or(-1.0))
}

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
        // One call into the Kotlin runtime: its payload is added where the
        // arguments are built.
        nilk_core::stats::native_call(8);
        let result = self.env.with_local_frame(16, |env| f(env));
        check(self.env, result, what)
    }

    fn set_char_sequence(&mut self, id: NodeId, text: &str) {
        let view = self.view(id);
        self.frame("setText", |env| {
            nilk_core::stats::native_bytes(text.len());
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
    /// One JNI call: `NilkCommands.apply` reads the buffer in place.
    fn apply_commands(&mut self, commands: &[u8]) {
        if commands.is_empty() {
            return;
        }
        let (jni, activity) = (self.jni, self.activity.clone());
        nilk_core::stats::native_bytes(commands.len());
        self.frame("applyCommands", |env| {
            // SAFETY: the buffer views `commands`, which outlives this
            // call; `NilkCommands.apply` reads it during the call only and
            // never writes to it or keeps it.
            let buffer = unsafe {
                env.new_direct_byte_buffer(commands.as_ptr().cast_mut(), commands.len())
            }?;
            // SAFETY: `apply` is `(Ldev/nilk/NilkActivity;Ljava/nio/ByteBuffer;I)V`,
            // looked up on this class; the arguments are the activity, a
            // ByteBuffer and an int.
            unsafe {
                env.call_static_method_unchecked(
                    jni.class(),
                    jni.apply,
                    ReturnType::Primitive(Primitive::Void),
                    &[
                        JValue::Object(activity.as_obj()).as_jni(),
                        JValue::Object(&buffer).as_jni(),
                        JValue::Int(commands.len() as jint).as_jni(),
                    ],
                )
            }?;
            Ok(())
        });
    }

    fn create_node(&mut self, id: NodeId, kind: NodeKind) {
        op(format_args!("create {id} {kind:?}"));
        let code = match kind {
            NodeKind::Text => 1,
            NodeKind::Button => 2,
            NodeKind::Image => 3,
            NodeKind::TextField => 4,
            NodeKind::ScrollView => 5,
            NodeKind::Navigator => 6,
            NodeKind::Screen => 7,
            NodeKind::Tabs => 8,
            // View, and kinds this backend does not know yet.
            _ => 0,
        };
        let activity = self.activity.clone();
        let global = self.frame("create_node", |env| {
            let view = env
                .call_static_method(
                    NILK_WIDGETS,
                    "create",
                    "(Landroid/content/Context;I)Landroid/view/View;",
                    &[JValue::Object(activity.as_obj()), JValue::Int(code)],
                )?
                .l()?;
            env.new_global_ref(&view)
        });
        self.nodes.insert(id, global);
    }

    fn set_prop(&mut self, node: NodeId, name: &str, value: &PropValue) {
        op(format_args!("set_prop {node} {name}={value:?}"));
        let view = self.view(node);
        self.frame("setProp", |env| {
            nilk_core::stats::native_bytes(name.len() + 24);
            let jname = env.new_string(name)?;
            let (kind, s, i, b) = match value {
                PropValue::Unset => (0, None, 0, false),
                PropValue::Str(s) => {
                    nilk_core::stats::native_bytes(s.len());
                    (1, Some(env.new_string(s)?), 0, false)
                }
                PropValue::Int(i) => (2, None, *i, false),
                PropValue::Float(f) => (3, None, *f as i64, false),
                PropValue::Bool(b) => (4, None, 0, *b),
            };
            let null = JObject::null();
            env.call_static_method(
                NILK_WIDGETS,
                "setProp",
                "(Landroid/view/View;Ljava/lang/String;ILjava/lang/String;JZ)V",
                &[
                    JValue::Object(view.as_obj()),
                    JValue::Object(&jname),
                    JValue::Int(kind),
                    JValue::Object(s.as_deref().unwrap_or(&null)),
                    JValue::Long(i),
                    JValue::Bool(b.into()),
                ],
            )?;
            Ok(())
        });
    }

    fn set_style_prop(&mut self, node: NodeId, prop: &StyleProp) {
        op(format_args!("style {node} {prop}"));
        let view = self.view(node);
        match prop {
            StyleProp::Background(color) => self.frame("setBackgroundColor", |env| {
                env.call_method(
                    view.as_obj(),
                    "setBackgroundColor",
                    "(I)V",
                    &[JValue::Int(color.0 as i32)],
                )?;
                Ok(())
            }),
            StyleProp::Opacity(opacity) => self.frame("setAlpha", |env| {
                env.call_method(
                    view.as_obj(),
                    "setAlpha",
                    "(F)V",
                    &[JValue::Float(*opacity)],
                )?;
                Ok(())
            }),
            StyleProp::Clip(radius) => self.frame("setClip", |env| {
                let r = radius.unwrap_or_default();
                env.call_static_method(
                    NILK_VIEW,
                    "setClip",
                    "(Landroid/view/View;ZFFFF)V",
                    &[
                        JValue::Object(view.as_obj()),
                        JValue::Bool(radius.is_some().into()),
                        JValue::Float(r.top_left),
                        JValue::Float(r.top_right),
                        JValue::Float(r.bottom_right),
                        JValue::Float(r.bottom_left),
                    ],
                )?;
                Ok(())
            }),
            StyleProp::Decoration(d) => self.frame("setDecoration", |env| {
                let (ints, floats) = encode_decoration(d);
                nilk_core::stats::native_bytes(ints.len() * 4 + floats.len() * 4);
                let jints = env.new_int_array(ints.len() as i32)?;
                env.set_int_array_region(&jints, 0, &ints)?;
                let jfloats = env.new_float_array(floats.len() as i32)?;
                env.set_float_array_region(&jfloats, 0, &floats)?;
                env.call_static_method(
                    NILK_VIEW,
                    "setDecoration",
                    "(Landroid/view/View;[I[F)V",
                    &[
                        JValue::Object(view.as_obj()),
                        JValue::Object(&jints),
                        JValue::Object(&jfloats),
                    ],
                )?;
                Ok(())
            }),
            _ => log::warn!("unsupported style {prop} on {node}"),
        }
    }

    fn set_frame(&mut self, node: NodeId, frame: Rect) {
        self.set_frames(&[(node, frame)]);
    }

    /// One JNI call for the whole layout pass.
    fn set_frames(&mut self, frames: &[(NodeId, Rect)]) {
        for (node, frame) in frames {
            op(format_args!("frame {node} {frame}"));
        }
        let views: Vec<GlobalRef> = frames.iter().map(|(n, _)| self.view(*n)).collect();
        let data: Vec<f32> = frames
            .iter()
            .flat_map(|(_, f)| [f.x, f.y, f.width, f.height])
            .collect();
        self.frame("setFrames", |env| {
            let array =
                env.new_object_array(views.len() as i32, "android/view/View", JObject::null())?;
            for (i, v) in views.iter().enumerate() {
                env.set_object_array_element(&array, i as i32, v.as_obj())?;
            }
            nilk_core::stats::native_bytes(views.len() * 8 + data.len() * 4);
            let floats = env.new_float_array(data.len() as i32)?;
            env.set_float_array_region(&floats, 0, &data)?;
            env.call_static_method(
                NILK_VIEW,
                "setFrames",
                "([Landroid/view/View;[F)V",
                &[JValue::Object(&array), JValue::Object(&floats)],
            )?;
            Ok(())
        });
    }

    fn measure_text(&mut self, text: &TextLayout, max_width: Option<f32>) -> Size {
        let activity = self.activity.clone();
        let packed = self.frame("measureText", |env| {
            let [runs, families, styles, params] = text_args(env, text)?;
            env.call_static_method(
                NILK_VIEW,
                "measureText",
                "(Landroid/content/Context;[Ljava/lang/String;[Ljava/lang/String;[I[IF)J",
                &[
                    JValue::Object(activity.as_obj()),
                    JValue::Object(&runs),
                    JValue::Object(&families),
                    JValue::Object(&styles),
                    JValue::Object(&params),
                    max_width_arg(max_width),
                ],
            )?
            .j()
        });
        unpack_size(packed)
    }

    fn set_text_layout(&mut self, node: NodeId, layout: &TextLayout) {
        op(format_args!("set_text_layout {node} {layout}"));
        let view = self.view(node);
        self.frame("applyText", |env| {
            let [runs, families, styles, params] = text_args(env, layout)?;
            env.call_static_method(
                NILK_VIEW,
                "applyText",
                "(Landroid/widget/TextView;[Ljava/lang/String;[Ljava/lang/String;[I[I)V",
                &[
                    JValue::Object(view.as_obj()),
                    JValue::Object(&runs),
                    JValue::Object(&families),
                    JValue::Object(&styles),
                    JValue::Object(&params),
                ],
            )?;
            Ok(())
        });
    }

    fn measure_texts(&mut self, texts: &[(&TextLayout, Option<f32>)]) -> Vec<Size> {
        if self.legacy || texts.len() < 2 {
            return texts
                .iter()
                .map(|(t, w)| self.measure_text(t, *w))
                .collect();
        }
        let bytes = nilk_core::commands::encode_texts(texts);
        nilk_core::stats::native_bytes(bytes.len());
        let (jni, activity) = (self.jni, self.activity.clone());
        let packed = self.frame("measureTexts", |env| {
            // SAFETY: the buffer views `bytes`, which outlives this call;
            // `NilkCommands.measureTexts` reads it during the call only and
            // never writes to it or keeps it.
            let buffer =
                unsafe { env.new_direct_byte_buffer(bytes.as_ptr().cast_mut(), bytes.len()) }?;
            // SAFETY: `measureTexts` is
            // `(Landroid/content/Context;Ljava/nio/ByteBuffer;II)[J`, looked
            // up on this class; the arguments are the activity (a Context),
            // a ByteBuffer and two ints.
            let sizes = unsafe {
                env.call_static_method_unchecked(
                    jni.class(),
                    jni.measure_texts,
                    ReturnType::Array,
                    &[
                        JValue::Object(activity.as_obj()).as_jni(),
                        JValue::Object(&buffer).as_jni(),
                        JValue::Int(bytes.len() as jint).as_jni(),
                        JValue::Int(texts.len() as jint).as_jni(),
                    ],
                )
            }?
            .l()?;
            let sizes = JLongArray::from(sizes);
            let mut out = vec![0; texts.len()];
            env.get_long_array_region(&sizes, 0, &mut out)?;
            Ok(out)
        });
        packed.into_iter().map(unpack_size).collect()
    }

    fn measure_node(&mut self, node: NodeId, max_width: Option<f32>) -> Size {
        if !self.legacy {
            let jni = self.jni;
            let packed = self.frame("measureNode", |env| {
                // SAFETY: `measureNode` is `(JF)J`, looked up on this class;
                // the arguments are a long and a float.
                unsafe {
                    env.call_static_method_unchecked(
                        jni.class(),
                        jni.measure_node,
                        ReturnType::Primitive(Primitive::Long),
                        &[
                            JValue::Long(node.0 as jlong).as_jni(),
                            max_width_arg(max_width).as_jni(),
                        ],
                    )
                }?
                .j()
            });
            return unpack_size(packed);
        }
        let view = self.view(node);
        let packed = self.frame("measure", |env| {
            env.call_static_method(
                NILK_VIEW,
                "measure",
                "(Landroid/view/View;F)J",
                &[JValue::Object(view.as_obj()), max_width_arg(max_width)],
            )?
            .j()
        });
        unpack_size(packed)
    }

    fn set_text(&mut self, node: NodeId, text: &str) {
        op(format_args!("set_text {node} {text:?}"));
        self.set_char_sequence(node, text);
    }

    fn insert_child(&mut self, parent: NodeId, child: NodeId, index: usize) {
        op(format_args!("insert {parent} <- {child} @{index}"));
        let (parent, child) = (self.view(parent), self.view(child));
        self.frame("insert_child", |env| {
            // A scroll view's children go in its content view.
            env.call_static_method(
                NILK_WIDGETS,
                "insert",
                "(Landroid/view/View;Landroid/view/View;I)V",
                &[
                    JValue::Object(parent.as_obj()),
                    JValue::Object(child.as_obj()),
                    JValue::Int(index as i32),
                ],
            )?;
            Ok(())
        });
    }

    fn remove_child(&mut self, parent: NodeId, child: NodeId) {
        op(format_args!("remove {parent} -/- {child}"));
        let (parent, child) = (self.view(parent), self.view(child));
        self.frame("remove_child", |env| {
            env.call_static_method(
                NILK_WIDGETS,
                "remove",
                "(Landroid/view/View;Landroid/view/View;)V",
                &[
                    JValue::Object(parent.as_obj()),
                    JValue::Object(child.as_obj()),
                ],
            )?;
            Ok(())
        });
    }

    fn set_event_handler(&mut self, node: NodeId, event: EventKind, enabled: bool) {
        op(format_args!("listen {node} {event:?} {enabled}"));
        let Some(code) = event_code(event) else {
            log::warn!("unsupported event {event:?} on {node}");
            return;
        };
        let view = self.view(node);
        self.frame("listen", |env| {
            env.call_static_method(
                NILK_WIDGETS,
                "listen",
                "(Landroid/view/View;JIZ)V",
                &[
                    JValue::Object(view.as_obj()),
                    JValue::Long(node.0 as jlong),
                    JValue::Int(code),
                    JValue::Bool(enabled.into()),
                ],
            )?;
            Ok(())
        });
    }

    fn set_content_size(&mut self, node: NodeId, size: Size) {
        op(format_args!(
            "content_size {node} {}x{}",
            size.width, size.height
        ));
        let view = self.view(node);
        self.frame("setContentSize", |env| {
            env.call_static_method(
                NILK_WIDGETS,
                "setContentSize",
                "(Landroid/view/View;FF)V",
                &[
                    JValue::Object(view.as_obj()),
                    JValue::Float(size.width),
                    JValue::Float(size.height),
                ],
            )?;
            Ok(())
        });
    }

    fn scroll_to(&mut self, node: NodeId, offset: f32, animated: bool) {
        op(format_args!(
            "scroll_to {node} {offset} animated={animated}"
        ));
        let view = self.view(node);
        self.frame("scrollTo", |env| {
            env.call_static_method(
                NILK_WIDGETS,
                "scrollTo",
                "(Landroid/view/View;FZ)V",
                &[
                    JValue::Object(view.as_obj()),
                    JValue::Float(offset),
                    JValue::Bool(animated.into()),
                ],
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
            env.set_field(root.as_obj(), "isRoot", "Z", JValue::Bool(1))?;
            env.call_method(
                activity.as_obj(),
                "setContentView",
                "(Landroid/view/View;)V",
                &[JValue::Object(root.as_obj())],
            )?;
            Ok(())
        });
    }

    fn set_stack(&mut self, navigator: NodeId, screens: &[NodeId], transition: Transition) {
        op(format_args!("stack {navigator} {screens:?} {transition:?}"));
        let nav = self.view(navigator);
        let views: Vec<GlobalRef> = screens.iter().map(|s| self.view(*s)).collect();
        let code = match transition {
            Transition::Push => 1,
            Transition::Pop => 2,
            _ => 0,
        };
        self.frame("setStack", |env| {
            let array =
                env.new_object_array(views.len() as i32, "android/view/View", JObject::null())?;
            for (i, v) in views.iter().enumerate() {
                env.set_object_array_element(&array, i as i32, v.as_obj())?;
            }
            env.call_static_method(
                NILK_NAV,
                "setStack",
                "(Landroid/view/View;[Landroid/view/View;I)V",
                &[
                    JValue::Object(nav.as_obj()),
                    JValue::Object(&array),
                    JValue::Int(code),
                ],
            )?;
            Ok(())
        });
    }

    fn screen_insets(&mut self, screen: NodeId) -> EdgeInsets {
        let [_, top, _, bottom] = SAFE_AREA.get();
        if !self.legacy {
            let jni = self.jni;
            let insets = self.frame("screenInsets", |env| {
                // SAFETY: `screenInsets` is `(JFF)[F`, looked up on this
                // class; the arguments are a long and two floats.
                let array = unsafe {
                    env.call_static_method_unchecked(
                        jni.class(),
                        jni.screen_insets,
                        ReturnType::Array,
                        &[
                            JValue::Long(screen.0 as jlong).as_jni(),
                            JValue::Float(top).as_jni(),
                            JValue::Float(bottom).as_jni(),
                        ],
                    )
                }?
                .l()?;
                let mut out = [0.0f32; 4];
                env.get_float_array_region(jni::objects::JFloatArray::from(array), 0, &mut out)?;
                Ok(out)
            });
            let [l, t, r, b] = insets;
            return EdgeInsets::only(l, t, r, b);
        }
        let view = self.view(screen);
        let insets = self.frame("screenInsets", |env| {
            let array = env
                .call_static_method(
                    NILK_NAV,
                    "screenInsets",
                    "(Landroid/view/View;FF)[F",
                    &[
                        JValue::Object(view.as_obj()),
                        JValue::Float(top),
                        JValue::Float(bottom),
                    ],
                )?
                .l()?;
            let mut out = [0.0f32; 4];
            env.get_float_array_region(jni::objects::JFloatArray::from(array), 0, &mut out)?;
            Ok(out)
        });
        let [l, t, r, b] = insets;
        EdgeInsets::only(l, t, r, b)
    }

    fn set_back_target(&mut self, navigator: Option<NodeId>) {
        op(format_args!("back_target {navigator:?}"));
        let view = navigator.map(|n| self.view(n));
        let activity = self.activity.clone();
        self.frame("setBackTarget", |env| {
            let null = JObject::null();
            env.call_method(
                activity.as_obj(),
                "setBackTarget",
                "(Landroid/view/View;)V",
                &[JValue::Object(view.as_ref().map_or(&null, |v| v.as_obj()))],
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

    fn waker(&self) -> Option<std::sync::Arc<dyn Fn() + Send + Sync>> {
        let vm = self.env.get_java_vm().ok()?;
        let activity = self.activity.clone();
        // `requestFlush` posts to the main looper: safe from any thread.
        Some(std::sync::Arc::new(move || {
            let Ok(mut env) = vm.attach_current_thread_permanently() else {
                return;
            };
            if env
                .call_method(activity.as_obj(), "requestFlush", "()V", &[])
                .is_err()
            {
                let _ = env.exception_clear();
            }
        }))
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
