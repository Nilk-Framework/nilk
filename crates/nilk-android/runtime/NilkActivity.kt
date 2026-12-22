package dev.nilk

import android.app.Activity
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.SystemClock
import android.view.Choreographer
import android.view.ViewTreeObserver
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger

/**
 * Thin shell: loads the Rust app library and hands the Activity to it.
 *
 * The Nilk runtime (signals, components, diffing, layout, text measurement)
 * runs on its own thread, "nilk", unless the app is launched with the
 * [MAIN_THREAD_RUNTIME] extra (for comparison): every call into Rust goes
 * through [rt]. The main thread only applies the buffers Rust posts
 * ([applyFrame]) and forwards events ([NilkEvents]). Rust calls
 * [requestFlush] when state changed; the flush then runs on the runtime's
 * looper after the current work.
 */
class NilkActivity : Activity() {
    private val mainHandler = Handler(Looper.getMainLooper())

    /** The runtime runs on its own thread (see the class documentation). */
    private var threaded = true
    /** Runs the runtime: [mainHandler], or the "nilk" thread's. */
    private lateinit var runtime: Handler

    /** Calls [f], a call into Rust, on the runtime's thread. */
    private fun rt(f: () -> Unit) {
        if (threaded) runtime.post { f() } else NilkEvents.inRust(f)
    }

    // Threaded: the window draws only once it shows what Rust laid out for
    // its size, so no frame shows a half-made screen.
    /** The last resize sent to Rust. */
    private var wantedGeneration = 0
    /** The last resize the applied buffers were laid out for. */
    private var shownGeneration = -1
    /** The last buffer applied had every control measured. */
    private var complete = false
    /** Until then at most (uptime ms): Rust may be stuck. */
    private var holdUntil = 0L
    /** Whether a frame has been let through: the splash screen is gone. */
    private var drawn = false
    private val hold = ViewTreeObserver.OnPreDrawListener {
        var held = threaded && (shownGeneration < wantedGeneration || !complete)
        if (held && SystemClock.uptimeMillis() > holdUntil) {
            android.util.Log.w("nilk", "drawing without the runtime's layout (late)")
            complete = true
            shownGeneration = wantedGeneration
            held = false
        }
        // The app may keep the splash screen up (`nilk::splash::hold`):
        // the system shows it until the first frame is drawn.
        if (!held && !drawn) {
            held = nativeSplashHeld()
            drawn = !held
        }
        !held
    }

    private fun holdFor(ms: Long) {
        holdUntil = maxOf(holdUntil, SystemClock.uptimeMillis() + ms)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        // The manifest gives this activity a launch theme (the splash
        // screen's window background): from here on it is the app's.
        if (applicationInfo.theme != 0) setTheme(applicationInfo.theme)
        super.onCreate(savedInstanceState)
        night = isNight(this)
        goEdgeToEdge()
        // Before Rust styles any text: its default colours are the theme's.
        NilkView.applyTheme(findViewById(android.R.id.content))
        System.loadLibrary(libraryName())
        threaded = !intent.getBooleanExtra(MAIN_THREAD_RUNTIME, false)
        runtime = if (threaded) Handler(runtimeLooper()) else mainHandler
        NilkEvents.wake = if (threaded) ({ handleEvents() }) else null
        if (threaded) {
            // The first frame waits for the first layout.
            holdFor(FIRST_FRAME_HOLD_MS)
        }
        window.decorView.viewTreeObserver.addOnPreDrawListener(hold)
        // Before Rust starts: plugins may be called during the first render.
        NilkPlugins.attach(this)
        // The launch intent, once: a recreated activity gets it again.
        if (savedInstanceState == null) {
            // A deep link that starts the app (unless a plugin's): before
            // the first render, so its navigators start at its screens.
            if (!NilkPlugins.onNewIntent(intent)) {
                linkOf(intent)?.let { url -> rt { nativeOpenUrl(url) } }
            }
        }
        // A first guess at the window size; the root view reports the real
        // one from its first measure pass, before anything is drawn.
        val m = resources.displayMetrics
        // Recreated (after a configuration change, or a restart of the
        // process the system stopped): the app's saved signals.
        savedInstanceState?.getByteArray(STATE_KEY)?.let { saved ->
            rt { nativeRestoreState(saved) }
        }
        // Before the first render, so it has the theme's colours.
        rt { nativeColorScheme(night) }
        // Text views draw at it already (sizes are in sp); the app reads it.
        // Changing it recreates the activity (it isn't in configChanges).
        val fontScale = resources.configuration.fontScale
        rt { nativeTextScale(fontScale) }
        rt { nativeStart(this, m.widthPixels / m.density, m.heightPixels / m.density, m.density) }
        if (Build.VERSION.SDK_INT >= 34) {
            // Predictive back: the navigator that would pop follows the
            // gesture.
            onBackInvokedDispatcher.registerOnBackInvokedCallback(
                android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                object : android.window.OnBackAnimationCallback {
                    private var target: NilkNavigator? = null
                    override fun onBackStarted(e: android.window.BackEvent) {
                        target = backTarget
                        target?.backStarted()
                    }
                    override fun onBackProgressed(e: android.window.BackEvent) {
                        target?.backProgressed(e.progress)
                    }
                    override fun onBackCancelled() {
                        target?.backCancelled()
                        target = null
                    }
                    override fun onBackInvoked() {
                        target = null
                        goBack()
                    }
                },
            )
        } else if (Build.VERSION.SDK_INT >= 33) {
            // Apps targeting Android 16 get no onBackPressed: back comes here.
            onBackInvokedDispatcher.registerOnBackInvokedCallback(
                android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT
            ) { goBack() }
        }
    }

    /** The navigator back would pop, as Rust last said (predictive back). */
    private var backTarget: NilkNavigator? = null

    /** Called from Rust (Backend::set_back_target). */
    @Suppress("unused")
    fun setBackTarget(navigator: android.view.View?) {
        backTarget = navigator as? NilkNavigator
    }

    /** Back: the app's handlers and navigators first. */
    fun goBack() {
        rt {
            if (!nativeBack()) {
                // What back does on Android 12+ without the app: the task
                // goes to the background, the activity (and the app's
                // state) stays.
                if (Looper.myLooper() == Looper.getMainLooper()) {
                    moveTaskToBack(true)
                } else {
                    mainHandler.post { moveTaskToBack(true) }
                }
            }
        }
    }

    /** The URL of a deep link (`ACTION_VIEW`), if [intent] is one. */
    private fun linkOf(intent: android.content.Intent?): String? =
        intent?.takeIf { it.action == android.content.Intent.ACTION_VIEW }?.dataString

    /** Back where the callback above isn't used: the navigators first. */
    @Deprecated("Android 13+ uses the OnBackInvokedCallback above")
    @Suppress("DEPRECATION")
    override fun onBackPressed() {
        // Not finish(): like Android 12+ does for launcher activities, the
        // task goes to the background and the app keeps its state.
        goBack()
    }

    override fun onStart() {
        super.onStart()
        rt { nativeAppState(APP_INACTIVE) }
    }

    override fun onResume() {
        super.onResume()
        rt { nativeAppState(APP_ACTIVE) }
    }

    override fun onPause() {
        rt { nativeAppState(APP_INACTIVE) }
        super.onPause()
    }

    override fun onStop() {
        rt { nativeAppState(APP_BACKGROUND) }
        super.onStop()
    }

    /** Before the system may stop the process: keep the saved signals. */
    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        savedState()?.let { outState.putByteArray(STATE_KEY, it) }
    }

    @Suppress("DEPRECATION")
    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        // UI_HIDDEN only means the app went to the background.
        if (level == TRIM_MEMORY_RUNNING_LOW || level == TRIM_MEMORY_RUNNING_CRITICAL ||
            level >= TRIM_MEMORY_BACKGROUND
        ) {
            rt { nativeMemoryWarning() }
        }
    }

    override fun onLowMemory() {
        super.onLowMemory()
        rt { nativeMemoryWarning() }
    }

    override fun onNewIntent(intent: android.content.Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        if (!NilkPlugins.onNewIntent(intent)) {
            linkOf(intent)?.let { url -> rt { nativeOpenUrl(url) } }
        }
    }

    @Deprecated("Deprecated in Java")
    @Suppress("DEPRECATION")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: android.content.Intent?) {
        if (!NilkPlugins.onActivityResult(requestCode, resultCode, data)) {
            super.onActivityResult(requestCode, resultCode, data)
        }
    }

    override fun onRequestPermissionsResult(
        requestCode: Int, permissions: Array<out String>, grantResults: IntArray
    ) {
        if (!NilkPlugins.onRequestPermissionsResult(requestCode, permissions, grantResults)) {
            super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        }
    }

    override fun onDestroy() {
        NilkPlugins.detach(this)
        mainHandler.removeCallbacksAndMessages(null)
        rt { nativeStop() }
        super.onDestroy()
    }

    /**
     * Called by the root [NilkView] when its size or the window insets
     * change (and on its first measure). [insets]: left, top, right, bottom
     * in dp.
     */
    fun onRootResized(widthDp: Float, heightDp: Float, density: Float, insets: FloatArray) {
        val generation = ++wantedGeneration
        if (threaded) holdFor(RESIZE_HOLD_MS)
        val (l, t, r, b) = insets.copyOf()
        rt { nativeResize(widthDp, heightDp, density, l, t, r, b, generation) }
    }

    private var keyboardDp = 0f

    /** Called by the root [NilkView] when the soft keyboard's inset changes. */
    fun onKeyboard(insetDp: Float) {
        if (insetDp == keyboardDp) return
        keyboardDp = insetDp
        rt { nativeKeyboard(insetDp) }
    }

    /** Whether the theme is dark: [onConfigurationChanged] compares. */
    private var night = false

    /**
     * Draws behind the status and navigation bars and the display cutout,
     * like Flutter: apps keep content clear of them with `SafeArea`. The
     * bars are transparent, with icons that contrast with the theme.
     */
    @Suppress("DEPRECATION")
    private fun goEdgeToEdge() {
        val w = window
        // The insets controller needs the decor view; this creates it.
        w.decorView
        w.statusBarColor = android.graphics.Color.TRANSPARENT
        w.navigationBarColor = android.graphics.Color.TRANSPARENT
        if (Build.VERSION.SDK_INT >= 28) {
            w.attributes.layoutInDisplayCutoutMode = if (Build.VERSION.SDK_INT >= 30) {
                android.view.WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
            } else {
                android.view.WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
            }
        }
        if (Build.VERSION.SDK_INT >= 29) {
            w.isNavigationBarContrastEnforced = false
            w.isStatusBarContrastEnforced = false
        }
        if (Build.VERSION.SDK_INT >= 30) w.setDecorFitsSystemWindows(false)
        // Android 11+: the window keeps its size and the root view gets
        // the keyboard's inset (Rust lays screens out above it). Before,
        // the window shrinks above the keyboard.
        w.setSoftInputMode(android.view.WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        setSystemBarIcons()
    }

    /** Dark icons on the light theme, light icons on the dark one. */
    @Suppress("DEPRECATION")
    private fun setSystemBarIcons() {
        val w = window
        if (Build.VERSION.SDK_INT >= 30) {
            val light = android.view.WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
                android.view.WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
            w.insetsController?.setSystemBarsAppearance(if (night) 0 else light, light)
        } else {
            var flags = android.view.View.SYSTEM_UI_FLAG_LAYOUT_STABLE or
                android.view.View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or
                android.view.View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
            if (!night) flags = flags or android.view.View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR
            if (!night && Build.VERSION.SDK_INT >= 26) {
                flags = flags or android.view.View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
            }
            w.decorView.systemUiVisibility = flags
        }
    }

    /**
     * The theme's window background, read again: the window set it once,
     * when the activity was created, and keeps it across a switch to or
     * from dark mode.
     */
    private fun setWindowBackground() {
        val a = theme.obtainStyledAttributes(intArrayOf(android.R.attr.windowBackground))
        try {
            a.getDrawable(0)?.let { window.setBackgroundDrawable(it) }
        } finally {
            a.recycle()
        }
    }

    /** Called by the root [NilkView] once attached to the window. */
    fun onRootAttached() = rt { nativeRemeasure() }

    override fun onConfigurationChanged(newConfig: android.content.res.Configuration) {
        super.onConfigurationChanged(newConfig)
        if (isNight(this) != night) {
            // The manifest handles uiMode: the activity stays, so its views
            // take the new theme's colours here.
            night = !night
            setSystemBarIcons()
            setWindowBackground()
            NilkView.applyTheme(findViewById(android.R.id.content))
            val dark = night
            rt { nativeColorScheme(dark) }
        }
        rt { nativeRemeasure() }
    }

    /** Called from Rust (Backend::request_flush). */
    @Suppress("unused")
    fun requestFlush() {
        if (threaded) {
            // From any thread; one pending flush is enough. While a buffer
            // is on its way to the screen the flush waits for the next
            // frame (frameShown), so the runtime posts at most about one
            // buffer per frame however often state changes.
            if (!flushPosted.compareAndSet(false, true)) return
            if (framesInFlight.get() == 0) {
                runtime.post(flushTask)
            } else {
                flushDeferred.set(true)
                // The frame may have been shown in between.
                if (framesInFlight.get() == 0 && flushDeferred.getAndSet(false)) {
                    runtime.post(flushTask)
                }
            }
            return
        }
        mainHandler.post {
            // Events that came in since the flush was asked for first.
            NilkEvents.drain()
            NilkEvents.inRust { nativeFlush() }
        }
    }

    /**
     * Threaded: events were queued for the runtime ([NilkEvents.drain]).
     * Handling them flushes only if state changed, through [requestFlush].
     */
    private fun handleEvents() {
        if (eventsPosted.compareAndSet(false, true)) runtime.post(eventsTask)
    }

    private val eventsPosted = AtomicBoolean(false)
    private val eventsTask = Runnable {
        eventsPosted.set(false)
        nativeHandleEvents()
    }

    private val flushPosted = AtomicBoolean(false)
    private val flushDeferred = AtomicBoolean(false)
    /** Buffers posted and not yet shown (applied, then a frame passed). */
    private val framesInFlight = AtomicInteger(0)

    /** The runtime's thread posted a buffer ([NilkCommands.post]). */
    fun framePosted() {
        framesInFlight.incrementAndGet()
    }

    private val frameShown = Choreographer.FrameCallback {
        if (framesInFlight.decrementAndGet() == 0 && flushDeferred.getAndSet(false)) {
            runtime.post(flushTask)
        }
    }
    private val flushTask = Runnable {
        flushPosted.set(false)
        nativeFlush()
    }

    /**
     * Applies a buffer the runtime's thread posted ([NilkCommands.post]),
     * on the main thread, then measures what Rust couldn't (views are the
     * main thread's) and sends it back.
     */
    fun applyFrame(
        bytes: ByteArray, generation: Int, seq: Long, complete: Boolean,
        nodes: LongArray, widths: FloatArray, screens: LongArray, top: Float, bottom: Float,
    ) {
        NilkCommands.applyPosted(this, bytes, seq)
        Choreographer.getInstance().postFrameCallback(frameShown)
        NilkEvents.handled(seq)
        shownGeneration = maxOf(shownGeneration, generation)
        this.complete = complete
        if (!complete) holdFor(MEASURE_HOLD_MS)
        if (nodes.isNotEmpty() || screens.isNotEmpty()) {
            val sizes = NilkCommands.measureNodes(nodes, widths)
            val insets = NilkCommands.screensInsets(screens, top, bottom)
            rt { nativeMeasured(nodes, widths, sizes, screens, insets, top, bottom) }
        }
    }

    /**
     * The app's saved signals, or null. Threaded: asked of the runtime's
     * thread, after the calls posted before (the app state changes); the
     * main thread waits for it, at most [SAVE_WAIT_MS], since Android wants
     * the bundle now. The only time the main thread waits for the runtime.
     */
    private fun savedState(): ByteArray? {
        if (!threaded) return NilkEvents.inRust { nativeSaveState() }
        var saved: ByteArray? = null
        val done = CountDownLatch(1)
        runtime.post {
            try {
                saved = nativeSaveState()
            } finally {
                done.countDown()
            }
        }
        if (!done.await(SAVE_WAIT_MS, TimeUnit.MILLISECONDS)) {
            android.util.Log.w("nilk", "saving state: the runtime did not answer in time")
        }
        return saved
    }

    /** The Rust library to load, from the `dev.nilk.lib` manifest entry. */
    private fun libraryName(): String =
        packageManager
            .getApplicationInfo(packageName, PackageManager.GET_META_DATA)
            .metaData
            .getString("dev.nilk.lib")!!

    private external fun nativeStart(
        activity: Activity, widthDp: Float, heightDp: Float, density: Float)
    private external fun nativeRemeasure()
    private external fun nativeSplashHeld(): Boolean
    private external fun nativeHandleEvents()
    private external fun nativeResize(
        widthDp: Float, heightDp: Float, density: Float,
        left: Float, top: Float, right: Float, bottom: Float, generation: Int)
    private external fun nativeMeasured(
        nodes: LongArray, widths: FloatArray, sizes: LongArray,
        screens: LongArray, insets: FloatArray, top: Float, bottom: Float)
    private external fun nativeFlush()
    private external fun nativeBack(): Boolean
    private external fun nativeOpenUrl(url: String)
    private external fun nativeColorScheme(dark: Boolean)
    private external fun nativeTextScale(scale: Float)
    private external fun nativeKeyboard(inset: Float)
    private external fun nativeStop()
    private external fun nativeAppState(state: Int)
    private external fun nativeMemoryWarning()
    private external fun nativeSaveState(): ByteArray?
    private external fun nativeRestoreState(saved: ByteArray)

    companion object {
        /**
         * Launch extra (boolean): run the Nilk runtime on the main thread,
         * as before Stage 3, to compare. Read once per activity.
         */
        const val MAIN_THREAD_RUNTIME = "dev.nilk.mainThreadRuntime"

        /** Whether [ctx] is in dark mode, so its theme is the dark one. */
        fun isNight(ctx: android.content.Context): Boolean =
            (ctx.resources.configuration.uiMode and
                android.content.res.Configuration.UI_MODE_NIGHT_MASK) ==
                android.content.res.Configuration.UI_MODE_NIGHT_YES

        private const val STATE_KEY = "dev.nilk.state"
        // As `AppState` in Rust.
        private const val APP_ACTIVE = 0
        private const val APP_INACTIVE = 1
        private const val APP_BACKGROUND = 2

        /** Longest the first frame waits for the first layout. */
        private const val FIRST_FRAME_HOLD_MS = 3000L
        /** Longest a frame waits for the layout after a resize. */
        private const val RESIZE_HOLD_MS = 300L
        /** Longest a frame waits for controls to be measured. */
        private const val MEASURE_HOLD_MS = 100L
        /** Longest `onSaveInstanceState` waits for the runtime. */
        private const val SAVE_WAIT_MS = 200L

        /** The runtime's thread: one per process, kept across activities. */
        private var runtimeThread: HandlerThread? = null

        @Synchronized
        private fun runtimeLooper(): Looper {
            val thread = runtimeThread ?: HandlerThread(
                "nilk", android.os.Process.THREAD_PRIORITY_DISPLAY,
            ).also {
                it.start()
                runtimeThread = it
            }
            return thread.looper
        }
    }
}
