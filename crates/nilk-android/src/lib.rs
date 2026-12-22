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
//! | `NilkActivity.nativeSplashHeld()`            | [`splash_held`] |
//! | `NilkActivity.nativeHandleEvents()`          | [`handle_events`] |
//! | `NilkActivity.nativeBack()`                  | [`back`]        |
//! | `NilkActivity.nativeOpenUrl(url)`            | [`open_url`]    |
//! | `NilkActivity.nativeColorScheme(dark)`       | [`color_scheme`] |
//! | `NilkActivity.nativeTextScale(scale)`        | [`text_scale`]  |
//! | `NilkActivity.nativeKeyboard(inset)`         | [`keyboard`]    |
//! | `NilkActivity.nativeStop()`                  | [`stop`]        |
//! | `NilkActivity.nativeMeasured(...)`           | [`measured`]    |
//! | `NilkEvents.nativeEvents(buffer, len, count, seq)` | [`on_events`] |
//!
//! Native events (presses, gestures, text edits, scrolls, image loads) are
//! queued in Kotlin and arrive together through `nativeEvents`, once per
//! looper turn; [`decode_event`] documents the kinds. Kotlin never calls
//! into Rust while Rust is running: an event raised meanwhile waits for
//! the next turn (`NilkEvents.inRust`).
//!
//! Rust sends the changes of each call as one command buffer
//! (`nilk_core::commands`) to `NilkCommands.apply`, which decodes it and
//! creates and updates the views (`NilkWidgets`, `NilkView`, `NilkNav`).
//! Rust also calls `NilkCommands` to measure texts (all of a layout pass
//! in one call) and, with the runtime on the main thread, controls and a
//! screen's insets. A flush is requested with `NilkActivity.requestFlush()`,
//! which posts `nativeFlush` to the runtime's `Handler`.
//!
//! # Threads
//! The runtime (the `VirtualDom` with its signals and components, diffing,
//! layout, text measurement and command encoding) runs on its own thread,
//! `nilk`, a `HandlerThread` that `NilkActivity` starts once per process.
//! Launched with the `dev.nilk.mainThreadRuntime` extra, it runs on the main
//! thread instead, as before (`nativeStart` finds out which).
//!
//! - Kotlin posts every entry point but `nativeEvents` to the runtime's
//!   looper. All state lives in a `thread_local!` there, and the backend
//!   borrows the per-call `JNIEnv`, which is `!Send`.
//! - Views belong to the main thread. On its own thread, the runtime encodes
//!   each call's changes into one buffer (a detached batch:
//!   [`CommandBuffer::batch_detached`]) and posts it with `NilkCommands.post`;
//!   the main thread applies it.
//! - Native events are decoded on the main thread (`nativeEvents`) and queued
//!   in a channel; the runtime handles them first in its next call.
//! - Text is measured on the runtime's thread, with a `TextView` that only
//!   that thread uses and that is never attached to a window.
//! - Controls (buttons, text fields) and screen insets can only be measured
//!   on the main thread: the backend answers from a [`MeasureCache`], and
//!   the main thread measures what it lacked after applying the buffer and
//!   sends it back ([`measured`]).
//! - A text field typed into after the runtime made a buffer keeps its text
//!   (Kotlin compares the event batch numbers).
//! - Back goes to the runtime; if nothing handles it, Kotlin sends the task
//!   to the background afterwards.
//! - The only time the main thread waits for the runtime is
//!   `onSaveInstanceState`, at most 200 ms, for the saved signals.
//! - Debug builds assert which thread each entry point runs on.
//!
//! # Layout
//! Containers are `NilkView`s, which place children at the frames Rust
//! sends (in dp; converted to pixels in Kotlin). The root `NilkView` calls
//! `nativeResize` from its `onMeasure`. On the main thread, Rust lays out
//! synchronously, so the first frame drawn is laid out. On its own thread,
//! Kotlin holds drawing until a buffer laid out for the new size, with every
//! control measured, is applied (at most 3 s for the first frame, 300 ms
//! after a resize).
//!
//! # Handles
//! Each native view is held in a JNI `GlobalRef` keyed by [`NodeId`];
//! `destroy_node` drops it. `nativeStop` unmounts the tree, so every
//! reference is released. Per-call local references are scoped with
//! `with_local_frame`.
#![cfg(target_os = "android")]

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

use jni::JNIEnv;
use jni::objects::{
    GlobalRef, JByteBuffer, JClass, JFloatArray, JLongArray, JObject, JStaticMethodID, JString,
    JValue,
};
use jni::signature::{Primitive, ReturnType};
use jni::sys::{jboolean, jfloat, jint, jlong};
use nilk_core::commands::CommandBuffer;
use nilk_core::measure_cache::MeasureCache;
use nilk_core::{
    Backend, DragEvent, EdgeInsets, Event, EventKind, NodeId, NodeKind, Offset, PressEvent,
    PropValue, Rect, ScrollEvent, Size, StyleProp, TapEvent, TextLayout, VirtualDom, Widget,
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
        // top: Float, right: Float, bottom: Float, generation: Int)`.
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
            generation: $crate::jni::sys::jint,
        ) {
            $crate::resize(
                env,
                width,
                height,
                density,
                [left, top, right, bottom],
                generation,
            );
        }

        // SAFETY: (no_mangle) unique JNI symbol; matches `nativeRemeasure()`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeRemeasure<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
        ) {
            $crate::remeasure(env);
        }

        // SAFETY: (no_mangle) unique JNI symbol; matches
        // `nativeSplashHeld(): Boolean`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeSplashHeld<'local>(
            _env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
        ) -> $crate::jni::sys::jboolean {
            $crate::splash_held().into()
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
        // `nativeHandleEvents()`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeHandleEvents<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
        ) {
            $crate::handle_events(env);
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

        // SAFETY: (no_mangle) unique JNI symbol; matches
        // `nativeColorScheme(dark: Boolean)`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeColorScheme<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
            dark: $crate::jni::sys::jboolean,
        ) {
            $crate::color_scheme(env, dark);
        }

        // SAFETY: (no_mangle) unique JNI symbol; matches
        // `nativeTextScale(scale: Float)`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeTextScale<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
            scale: $crate::jni::sys::jfloat,
        ) {
            $crate::text_scale(env, scale);
        }

        // SAFETY: (no_mangle) unique JNI symbol; matches
        // `nativeKeyboard(inset: Float)`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeKeyboard<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
            inset: $crate::jni::sys::jfloat,
        ) {
            $crate::keyboard(env, inset);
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
        // `NilkEvents.nativeEvents(events: ByteBuffer, length: Int,
        // count: Int, seq: Long)`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkEvents_nativeEvents<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _class: $crate::jni::objects::JClass<'local>,
            events: $crate::jni::objects::JByteBuffer<'local>,
            length: $crate::jni::sys::jint,
            count: $crate::jni::sys::jint,
            seq: $crate::jni::sys::jlong,
        ) {
            $crate::on_events(env, events, length, count, seq);
        }

        // SAFETY: (no_mangle) unique JNI symbol; matches `nativeMeasured(
        // nodes: LongArray, widths: FloatArray, sizes: LongArray, screens:
        // LongArray, insets: FloatArray, top: Float, bottom: Float)`.
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_nilk_NilkActivity_nativeMeasured<'local>(
            env: $crate::jni::JNIEnv<'local>,
            _this: $crate::jni::objects::JObject<'local>,
            nodes: $crate::jni::objects::JLongArray<'local>,
            widths: $crate::jni::objects::JFloatArray<'local>,
            sizes: $crate::jni::objects::JLongArray<'local>,
            screens: $crate::jni::objects::JLongArray<'local>,
            insets: $crate::jni::objects::JFloatArray<'local>,
            top: $crate::jni::sys::jfloat,
            bottom: $crate::jni::sys::jfloat,
        ) {
            $crate::measured(env, nodes, widths, sizes, screens, insets, [top, bottom]);
        }
    };
}

const LOG_TAG: &str = "nilk";

/// Per-Activity state. Lives only on the runtime thread (see the module
/// documentation).
struct State {
    activity: GlobalRef,
    dom: VirtualDom,
    /// Changes not yet sent, and the prop names `NilkCommands` knows.
    commands: CommandBuffer,
    jni: Jni,
    /// The runtime has its own thread: changes are posted to the main
    /// thread, and controls and screens are measured there afterwards.
    threaded: bool,
    /// Threaded: what the main thread measured.
    measured: MeasureCache,
    /// Threaded: the commands of the current call, posted at its end.
    outgoing: Vec<u8>,
    /// Threaded: the last event batch handled (`NilkEvents.seq`).
    event_seq: i64,
    /// Threaded: the last buffer posted lacked measurements (Kotlin holds
    /// drawing until one doesn't).
    incomplete: bool,
}

/// Whether the runtime runs on its own thread, as `nativeStart` found.
static THREADED: AtomicBool = AtomicBool::new(false);

type EventBatch = (i64, Vec<(NodeId, Event)>);

/// Threaded: event batches decoded on the main thread, for the runtime
/// thread. A lock-free stack: senders push with a compare-and-swap, and
/// the runtime takes the whole stack at once, so no node is ever popped
/// alone (no ABA). Smaller than `std::sync::mpsc`, which builds all three
/// of its channel kinds.
struct EventQueue {
    head: AtomicPtr<QueuedBatch>,
}

struct QueuedBatch {
    batch: EventBatch,
    next: *mut QueuedBatch,
}

// Batches cross threads through raw pointers; the compiler can't check it.
const _: fn() = || {
    fn send<T: Send>() {}
    send::<EventBatch>();
};

static EVENTS: EventQueue = EventQueue {
    head: AtomicPtr::new(std::ptr::null_mut()),
};

impl EventQueue {
    fn push(&self, batch: EventBatch) {
        let node = Box::into_raw(Box::new(QueuedBatch {
            batch,
            next: std::ptr::null_mut(),
        }));
        let mut head = self.head.load(Ordering::Relaxed);
        loop {
            // SAFETY: `node` came from `Box::into_raw` above and is not
            // shared until the exchange below succeeds.
            unsafe { (*node).next = head };
            match self
                .head
                .compare_exchange_weak(head, node, Ordering::Release, Ordering::Relaxed)
            {
                Ok(_) => return,
                Err(now) => head = now,
            }
        }
    }

    /// Every batch pushed so far, oldest first.
    fn take_all(&self) -> Vec<EventBatch> {
        let mut node = self.head.swap(std::ptr::null_mut(), Ordering::Acquire);
        let mut batches = Vec::new();
        while !node.is_null() {
            // SAFETY: every node came from `Box::into_raw` in `push`; the
            // swap above took this list out of the queue, so this thread
            // owns each node exactly once.
            let boxed = unsafe { Box::from_raw(node) };
            node = boxed.next;
            batches.push(boxed.batch);
        }
        batches.reverse();
        batches
    }
}

/// Classes and method ids of the calls made on every flush, looked up once
/// (`find_class` must run on the UI thread, which has the app's class
/// loader).
struct Jni {
    commands: GlobalRef,
    apply: JStaticMethodID,
    post: JStaticMethodID,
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
            post: env.get_static_method_id(
                &class,
                "post",
                "(Ldev/nilk/NilkActivity;[BIJZZ[J[F[JFF)V",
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
    /// Whether the system is in dark mode, from `nativeColorScheme`;
    /// kept for the next `nativeStart` too.
    #[allow(clippy::missing_const_for_thread_local)]
    static DARK: Cell<bool> = const { Cell::new(false) };
    /// The system font scale, from `nativeTextScale`; kept for the next
    /// `nativeStart` too.
    #[allow(clippy::missing_const_for_thread_local)]
    static TEXT_SCALE: Cell<f32> = const { Cell::new(1.0) };
    #[allow(clippy::missing_const_for_thread_local)]
    static SAFE_AREA: Cell<[f32; 4]> = const { Cell::new([0.0; 4]) };
    /// The last `nativeResize` handled (threaded: Kotlin holds drawing
    /// until a buffer for it arrives).
    #[allow(clippy::missing_const_for_thread_local)]
    static RESIZE_GEN: Cell<i32> = const { Cell::new(0) };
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
    // One copy of the body below for all entry points (library size).
    let mut f = Some(f);
    with_state_dyn(env, what, &mut |dom, backend| {
        if let Some(f) = f.take() {
            f(dom, backend);
        }
    });
}

fn with_state_dyn(
    env: &mut JNIEnv<'_>,
    what: &str,
    f: &mut dyn FnMut(&mut VirtualDom, &mut dyn Backend),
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
            dom,
            commands,
            jni,
            threaded,
            measured,
            outgoing,
            event_seq,
            incomplete,
        }) = guard.as_mut()
        else {
            log::warn!("{what} after nativeStop; ignoring");
            return;
        };
        let mut backend = AndroidBackend {
            env,
            activity,
            jni,
            threaded: *threaded,
            measured,
            outgoing,
            incomplete,
        };
        if !*threaded {
            // Every change of this call goes out in one JNI call.
            let mut batched = commands.batch(&mut backend);
            f(dom, &mut batched);
            batched.flush();
            return;
        }
        // Threaded: the events the main thread queued come first, then the
        // call; everything goes to the main thread in one buffer.
        let batches = EVENTS.take_all();
        {
            let mut batched = commands.batch_detached(&mut backend);
            for (seq, events) in batches {
                for (node, event) in events {
                    dom.handle_event(&mut batched, node, event);
                }
                *event_seq = seq;
            }
            f(dom, &mut batched);
            batched.flush();
        }
        let again = commands.take_flush_request();
        backend.post(RESIZE_GEN.get(), *event_seq, again);
    });
}

/// Whether this thread runs the main `Looper`.
fn on_main_looper(env: &mut JNIEnv<'_>) -> bool {
    let on_main = env.with_local_frame(4, |env| -> jni::errors::Result<bool> {
        let looper = "android/os/Looper";
        let sig = "()Landroid/os/Looper;";
        let mine = env.call_static_method(looper, "myLooper", sig, &[])?.l()?;
        let main = env
            .call_static_method(looper, "getMainLooper", sig, &[])?
            .l()?;
        env.is_same_object(&mine, &main)
    });
    check(env, on_main, "main-thread check")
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
        let threaded = !on_main_looper(&mut env);
        THREADED.store(threaded, Ordering::Release);
        log::info!(
            "nativeStart: mounting app ({})",
            if threaded {
                "runtime on its own thread"
            } else {
                "runtime on the main thread"
            }
        );
        // A recreated Activity without nativeStop: drop the stale state
        // (and its VirtualDom) first.
        STATE.with_borrow_mut(|s| *s = None);

        install_plugin_hub(&mut env);
        let jni = Jni::new(&mut env);
        let jni = check(&mut env, jni, "NilkCommands method ids");
        let activity = env.new_global_ref(&activity);
        let activity = check(&mut env, activity, "new_global_ref(activity)");
        STATE.with_borrow_mut(|s| {
            *s = Some(State {
                activity,
                dom: VirtualDom::new(root),
                commands: CommandBuffer::new(),
                jni,
                threaded,
                measured: MeasureCache::new(),
                outgoing: Vec::new(),
                event_seq: 0,
                incomplete: false,
            })
        });
        with_state(&mut env, "nativeStart", |dom, b| {
            dom.set_window(b, metrics(width, height, density, [0.0; 4]));
            dom.set_color_scheme(b, color_scheme_of(DARK.get()));
            dom.set_text_scale(b, TEXT_SCALE.get());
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
    generation: jint,
) {
    nilk_core::ffi_guard("nativeResize", (), || {
        debug_assert_runtime_thread(&mut env);
        SAFE_AREA.set(insets);
        RESIZE_GEN.set(generation);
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
        debug_assert_runtime_thread(&mut env);
        with_state(&mut env, "nativeRemeasure", |dom, b| dom.remeasure(b));
    });
}

/// Implementation of `NilkActivity.nativeFlush()`.
#[doc(hidden)]
pub fn flush(mut env: JNIEnv<'_>) {
    nilk_core::ffi_guard("nativeFlush", (), || {
        debug_assert_runtime_thread(&mut env);
        with_state(&mut env, "nativeFlush", |dom, b| dom.flush(b));
    });
}

/// Implementation of `NilkActivity.nativeHandleEvents()` (runtime on its
/// own thread): handles the events the main thread queued, like
/// `nativeEvents` does on the main thread. No flush unless one was asked
/// for; that one goes through `requestFlush`, at most one per frame.
#[doc(hidden)]
pub fn handle_events(mut env: JNIEnv<'_>) {
    nilk_core::ffi_guard("nativeHandleEvents", (), || {
        debug_assert_runtime_thread(&mut env);
        // `with_state` handles the queued events before the call.
        with_state(&mut env, "nativeHandleEvents", |_, _| {});
    });
}

/// Implementation of `NilkActivity.nativeBack()`: `true` if the app
/// handled the back button (a navigator popped).
#[doc(hidden)]
pub fn back(mut env: JNIEnv<'_>) -> bool {
    nilk_core::ffi_guard("nativeBack", false, || {
        debug_assert_runtime_thread(&mut env);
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
        // Before `nativeStart` too, on the thread that will run the
        // runtime: `nativeStart` hasn't said which yet.
        let url = env.get_string(&url);
        let url = String::from(check(&mut env, url, "get_string(url)"));
        log::info!("nativeOpenUrl: {}", nilk_core::debug::redact_url(&url));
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
        debug_assert_runtime_thread(&mut env);
        with_state(&mut env, "nativeStop", |dom, b| dom.unmount(b));
        let state = STATE.with_borrow_mut(Option::take);
        if let Some(state) = state {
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

fn color_scheme_of(dark: bool) -> nilk_core::ColorScheme {
    if dark {
        nilk_core::ColorScheme::Dark
    } else {
        nilk_core::ColorScheme::Light
    }
}

/// Implementation of `NilkActivity.nativeColorScheme(dark)`: the system
/// switched between light and dark mode. Also called before `nativeStart`,
/// so the first render has the right colors.
#[doc(hidden)]
pub fn color_scheme(mut env: JNIEnv<'_>, dark: jboolean) {
    nilk_core::ffi_guard("nativeColorScheme", (), || {
        debug_assert_runtime_thread(&mut env);
        let dark = dark != 0;
        DARK.set(dark);
        if STATE.with_borrow(Option::is_none) {
            return;
        }
        with_state(&mut env, "nativeColorScheme", |dom, b| {
            dom.set_color_scheme(b, color_scheme_of(dark));
            dom.flush(b);
        });
    });
}

/// Implementation of `NilkActivity.nativeTextScale(scale)`: the system
/// font scale (`Configuration.fontScale`). Text views already draw at it
/// (sizes are in `sp`); this tells the app. Called before `nativeStart`.
#[doc(hidden)]
pub fn text_scale(mut env: JNIEnv<'_>, scale: jfloat) {
    nilk_core::ffi_guard("nativeTextScale", (), || {
        debug_assert_runtime_thread(&mut env);
        TEXT_SCALE.set(scale);
        if STATE.with_borrow(Option::is_none) {
            return;
        }
        with_state(&mut env, "nativeTextScale", |dom, b| {
            dom.set_text_scale(b, scale);
            dom.flush(b);
        });
    });
}

/// Implementation of `NilkActivity.nativeKeyboard(inset)`: how much of the
/// window the soft keyboard covers, in dp from its bottom edge (0: hidden).
#[doc(hidden)]
pub fn keyboard(mut env: JNIEnv<'_>, inset: jfloat) {
    nilk_core::ffi_guard("nativeKeyboard", (), || {
        debug_assert_runtime_thread(&mut env);
        if STATE.with_borrow(Option::is_none) {
            return;
        }
        with_state(&mut env, "nativeKeyboard", |dom, b| {
            dom.set_keyboard_inset(b, inset);
            dom.flush(b);
        });
    });
}

/// Implementation of `NilkActivity.nativeSplashHeld()`: whether the app is
/// keeping the splash screen up. Called on the main thread, before the
/// first frame is drawn; it only reads [`nilk_core::splash`].
pub fn splash_held() -> bool {
    nilk_core::ffi_guard("nativeSplashHeld", false, nilk_core::splash::is_held)
}

/// Implementation of `NilkActivity.nativeAppState(state)`: 0 active, 1
/// inactive, 2 background.
#[doc(hidden)]
pub fn app_state(mut env: JNIEnv<'_>, state: jint) {
    nilk_core::ffi_guard("nativeAppState", (), || {
        debug_assert_runtime_thread(&mut env);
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
        debug_assert_runtime_thread(&mut env);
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
        debug_assert_runtime_thread(&mut env);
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
pub fn restore_state(env: JNIEnv<'_>, saved: jni::objects::JByteArray<'_>) {
    nilk_core::ffi_guard("nativeRestoreState", (), || {
        // Before `nativeStart` too, on the thread that will run the
        // runtime: `nativeStart` hasn't said which yet.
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

/// Decodes an event of a `nativeEvents` batch. Lengths are in dp.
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

/// The events `NilkEvents` queued (its `queue` documents the layout),
/// handled in order; their changes go out together.
#[doc(hidden)]
pub fn on_events(
    mut env: JNIEnv<'_>,
    events: JByteBuffer<'_>,
    length: jint,
    count: jint,
    seq: jlong,
) {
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
        if THREADED.load(Ordering::Acquire) {
            // The runtime thread takes them on its next call (Kotlin posts
            // a flush).
            EVENTS.push((seq, decoded));
            return;
        }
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

/// Implementation of `NilkActivity.nativeMeasured(...)` (threaded): what
/// the main thread measured after applying a buffer. `nodes[i]` at most
/// `widths[i]` wide (negative: no limit) measures `sizes[i]` (packed);
/// `screens[i]` has the insets `insets[4i..4i+4]` for the safe area's
/// `top_bottom`. Controls and screens whose measurement differs from what
/// was used are laid out again.
#[doc(hidden)]
pub fn measured(
    mut env: JNIEnv<'_>,
    nodes: JLongArray<'_>,
    widths: JFloatArray<'_>,
    sizes: JLongArray<'_>,
    screens: JLongArray<'_>,
    insets: JFloatArray<'_>,
    top_bottom: [jfloat; 2],
) {
    nilk_core::ffi_guard("nativeMeasured", (), || {
        debug_assert_runtime_thread(&mut env);
        let read = (|| -> jni::errors::Result<_> {
            let n = env.get_array_length(&nodes)? as usize;
            let mut ids = vec![0; n];
            let mut ws = vec![0.0; n];
            let mut packed = vec![0; n];
            env.get_long_array_region(&nodes, 0, &mut ids)?;
            env.get_float_array_region(&widths, 0, &mut ws)?;
            env.get_long_array_region(&sizes, 0, &mut packed)?;
            let m = env.get_array_length(&screens)? as usize;
            let mut sids = vec![0; m];
            let mut ins = vec![0.0; 4 * m];
            env.get_long_array_region(&screens, 0, &mut sids)?;
            env.get_float_array_region(&insets, 0, &mut ins)?;
            Ok((ids, ws, packed, sids, ins))
        })();
        let (ids, ws, packed, sids, ins) = check(&mut env, read, "nativeMeasured arrays");
        STATE.with_borrow_mut(|s| {
            let Some(s) = s.as_mut() else {
                return;
            };
            for ((id, w), p) in ids.iter().zip(&ws).zip(&packed) {
                let node = NodeId(*id as u64);
                let width = (*w >= 0.0).then_some(*w);
                if s.measured.set_size(node, width, unpack_size(*p)) {
                    s.dom.native_size_changed(node);
                }
            }
            let mut insets_changed = false;
            for (i, id) in sids.iter().enumerate() {
                let [l, t, r, b] = [ins[4 * i], ins[4 * i + 1], ins[4 * i + 2], ins[4 * i + 3]];
                let screen = NodeId(*id as u64);
                insets_changed |=
                    s.measured
                        .set_insets(screen, top_bottom, EdgeInsets::only(l, t, r, b));
            }
            if insets_changed {
                s.dom.screen_insets_changed();
            }
        });
        with_state(&mut env, "nativeMeasured", |dom, b| dom.flush(b));
    });
}

/// [`Backend`] over JNI, constructed per call around that call's `JNIEnv`.
///
/// It only ever sits behind a [`Batched`](nilk_core::commands::Batched)
/// (see [`with_state`]): changes reach it encoded, in
/// [`apply_commands`](Backend::apply_commands), and the views live in
/// `NilkCommands`, by node id. It answers the calls that return a value.
struct AndroidBackend<'a, 'local> {
    env: &'a mut JNIEnv<'local>,
    activity: &'a GlobalRef,
    jni: &'a Jni,
    /// The runtime has its own thread: see [`State::threaded`].
    threaded: bool,
    measured: &'a mut MeasureCache,
    outgoing: &'a mut Vec<u8>,
    incomplete: &'a mut bool,
}

fn unpack_size(v: jlong) -> Size {
    Size {
        width: f32::from_bits((v as u64 >> 32) as u32),
        height: f32::from_bits(v as u64 as u32),
    }
}

impl AndroidBackend<'_, '_> {
    /// Threaded: posts this call's buffer to the main thread with what it
    /// must measure afterwards, in one JNI call (`NilkCommands.post`).
    /// `generation`: the last resize handled; `event_seq`: the last event
    /// batch handled; `again`: the runtime asked for another flush.
    fn post(&mut self, generation: i32, event_seq: i64, again: bool) {
        let complete = self.measured.is_complete();
        let (sizes, screens) = self.measured.take_wanted();
        // Measurements that changed nothing still end the wait for them.
        let settled = complete && *self.incomplete;
        if self.outgoing.is_empty() && sizes.is_empty() && screens.is_empty() && !again && !settled
        {
            return;
        }
        *self.incomplete = !complete;
        let [_, top, _, bottom] = SAFE_AREA.get();
        let bytes = std::mem::take(self.outgoing);
        nilk_core::stats::native_bytes(bytes.len());
        let (jni, activity) = (self.jni, self.activity.clone());
        self.frame("post", |env| {
            let buffer = env.byte_array_from_slice(&bytes)?;
            let ids: Vec<jlong> = sizes.iter().map(|(n, _)| n.0 as jlong).collect();
            let widths: Vec<jfloat> = sizes.iter().map(|(_, w)| w.unwrap_or(-1.0)).collect();
            let sids: Vec<jlong> = screens.iter().map(|n| n.0 as jlong).collect();
            let id_array = env.new_long_array(ids.len() as jint)?;
            env.set_long_array_region(&id_array, 0, &ids)?;
            let width_array = env.new_float_array(widths.len() as jint)?;
            env.set_float_array_region(&width_array, 0, &widths)?;
            let screen_array = env.new_long_array(sids.len() as jint)?;
            env.set_long_array_region(&screen_array, 0, &sids)?;
            // SAFETY: `post` is
            // `(Ldev/nilk/NilkActivity;[BIJZZ[J[F[JFF)V`, looked up on this
            // class; the arguments are the activity, a byte array, an int, a
            // long, two booleans, a long array, a float array, a long array
            // and two floats.
            unsafe {
                env.call_static_method_unchecked(
                    jni.class(),
                    jni.post,
                    ReturnType::Primitive(Primitive::Void),
                    &[
                        JValue::Object(activity.as_obj()).as_jni(),
                        JValue::Object(&buffer).as_jni(),
                        JValue::Int(generation).as_jni(),
                        JValue::Long(event_seq).as_jni(),
                        JValue::Bool(complete.into()).as_jni(),
                        JValue::Bool(again.into()).as_jni(),
                        JValue::Object(&id_array).as_jni(),
                        JValue::Object(&width_array).as_jni(),
                        JValue::Object(&screen_array).as_jni(),
                        JValue::Float(top).as_jni(),
                        JValue::Float(bottom).as_jni(),
                    ],
                )
            }?;
            Ok(())
        });
        // Keep the allocation for the next call.
        let mut bytes = bytes;
        bytes.clear();
        *self.outgoing = bytes;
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
}

/// Why the change methods below are never called.
const BATCHED: &str = "changes reach the Android backend as command buffers";

impl Backend for AndroidBackend<'_, '_> {
    /// One JNI call: `NilkCommands.apply` reads the buffer in place.
    fn apply_commands(&mut self, commands: &[u8]) {
        if commands.is_empty() {
            return;
        }
        if self.threaded {
            // Posted with the call's other changes (see `post`).
            self.outgoing.extend_from_slice(commands);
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

    fn measure_text(&mut self, text: &TextLayout, max_width: Option<f32>) -> Size {
        self.measure_texts(&[(text, max_width)])[0]
    }

    /// One JNI call for all of `texts`.
    fn measure_texts(&mut self, texts: &[(&TextLayout, Option<f32>)]) -> Vec<Size> {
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
        if self.threaded {
            // Views are the main thread's: measured there, later.
            return self.measured.size(node, max_width);
        }
        let jni = self.jni;
        let packed = self.frame("measureNode", |env| {
            // SAFETY: `measureNode` is `(JF)J`, looked up on this class; the
            // arguments are a long and a float.
            unsafe {
                env.call_static_method_unchecked(
                    jni.class(),
                    jni.measure_node,
                    ReturnType::Primitive(Primitive::Long),
                    &[
                        JValue::Long(node.0 as jlong).as_jni(),
                        // `NilkView` takes a negative width for "no limit".
                        JValue::Float(max_width.unwrap_or(-1.0)).as_jni(),
                    ],
                )
            }?
            .j()
        });
        unpack_size(packed)
    }

    fn forget_measure(&mut self, node: NodeId, destroyed: bool) {
        if self.threaded {
            self.measured.forget(node, destroyed);
        }
    }

    fn screen_insets(&mut self, screen: NodeId) -> EdgeInsets {
        let [_, top, _, bottom] = SAFE_AREA.get();
        if self.threaded {
            return self.measured.insets(screen, [top, bottom]);
        }
        let jni = self.jni;
        let [l, t, r, b] = self.frame("screenInsets", |env| {
            // SAFETY: `screenInsets` is `(JFF)[F`, looked up on this class;
            // the arguments are a long and two floats.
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
        EdgeInsets::only(l, t, r, b)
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

    fn create_node(&mut self, _: NodeId, _: NodeKind) {
        unreachable!("{BATCHED}")
    }
    fn set_prop(&mut self, _: NodeId, _: &str, _: &PropValue) {
        unreachable!("{BATCHED}")
    }
    fn set_style_prop(&mut self, _: NodeId, _: &StyleProp) {
        unreachable!("{BATCHED}")
    }
    fn set_text(&mut self, _: NodeId, _: &str) {
        unreachable!("{BATCHED}")
    }
    fn insert_child(&mut self, _: NodeId, _: NodeId, _: usize) {
        unreachable!("{BATCHED}")
    }
    fn remove_child(&mut self, _: NodeId, _: NodeId) {
        unreachable!("{BATCHED}")
    }
    fn set_frame(&mut self, _: NodeId, _: Rect) {
        unreachable!("{BATCHED}")
    }
    fn set_event_handler(&mut self, _: NodeId, _: EventKind, _: bool) {
        unreachable!("{BATCHED}")
    }
    fn destroy_node(&mut self, _: NodeId) {
        unreachable!("{BATCHED}")
    }
    fn mount_root(&mut self, _: NodeId) {
        unreachable!("{BATCHED}")
    }
    fn request_flush(&mut self) {
        unreachable!("{BATCHED}")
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
        assert!(
            on_main_looper(env),
            "Nilk main-thread entry point called off the main thread"
        );
    }
}

/// Debug-only check that we are on the runtime's thread: the main thread,
/// or the runtime's own (see the module documentation).
fn debug_assert_runtime_thread(env: &mut JNIEnv<'_>) {
    if cfg!(debug_assertions) {
        let threaded = THREADED.load(Ordering::Acquire);
        assert_eq!(
            on_main_looper(env),
            !threaded,
            "Nilk runtime entry point called on the wrong thread"
        );
    }
}
