package dev.nilk

import android.app.Activity
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper

/**
 * Thin shell: loads the Rust app library and hands the Activity to it.
 * Rust calls [requestFlush] when state changed; the flush then runs on the
 * main looper after the current event.
 */
class NilkActivity : Activity() {
    private val mainHandler = Handler(Looper.getMainLooper())

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        goEdgeToEdge()
        System.loadLibrary(libraryName())
        // Before Rust starts: plugins may be called during the first render.
        NilkPlugins.attach(this)
        // The launch intent, once: a recreated activity gets it again.
        if (savedInstanceState == null) {
            // A deep link that starts the app (unless a plugin's): before
            // the first render, so its navigators start at its screens.
            if (!NilkPlugins.onNewIntent(intent)) {
                linkOf(intent)?.let { NilkEvents.inRust { nativeOpenUrl(it) } }
            }
        }
        // A first guess at the window size; the root view reports the real
        // one from its first measure pass, before anything is drawn.
        val m = resources.displayMetrics
        // Recreated (after a configuration change, or a restart of the
        // process the system stopped): the app's saved signals.
        savedInstanceState?.getByteArray(STATE_KEY)?.let { saved ->
            NilkEvents.inRust { nativeRestoreState(saved) }
        }
        NilkEvents.batched = !intent.getBooleanExtra(LEGACY_BRIDGE, false)
        NilkEvents.inRust {
            nativeStart(this, m.widthPixels / m.density, m.heightPixels / m.density, m.density)
        }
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
        if (!NilkEvents.inRust { nativeBack() }) {
            // What back does on Android 12+ without the app: the task goes
            // to the background, the activity (and the app's state) stays.
            moveTaskToBack(true)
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
        NilkEvents.inRust { nativeAppState(APP_INACTIVE) }
    }

    override fun onResume() {
        super.onResume()
        NilkEvents.inRust { nativeAppState(APP_ACTIVE) }
    }

    override fun onPause() {
        NilkEvents.inRust { nativeAppState(APP_INACTIVE) }
        super.onPause()
    }

    override fun onStop() {
        NilkEvents.inRust { nativeAppState(APP_BACKGROUND) }
        super.onStop()
    }

    /** Before the system may stop the process: keep the saved signals. */
    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        NilkEvents.inRust { nativeSaveState() }?.let { outState.putByteArray(STATE_KEY, it) }
    }

    @Suppress("DEPRECATION")
    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        // UI_HIDDEN only means the app went to the background.
        if (level == TRIM_MEMORY_RUNNING_LOW || level == TRIM_MEMORY_RUNNING_CRITICAL ||
            level >= TRIM_MEMORY_BACKGROUND
        ) {
            NilkEvents.inRust { nativeMemoryWarning() }
        }
    }

    override fun onLowMemory() {
        super.onLowMemory()
        NilkEvents.inRust { nativeMemoryWarning() }
    }

    override fun onNewIntent(intent: android.content.Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        if (!NilkPlugins.onNewIntent(intent)) {
            linkOf(intent)?.let { NilkEvents.inRust { nativeOpenUrl(it) } }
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
        NilkEvents.inRust { nativeStop() }
        super.onDestroy()
    }

    /**
     * Called by the root [NilkView] when its size or the window insets
     * change (and on its first measure). [insets]: left, top, right, bottom
     * in dp.
     */
    fun onRootResized(widthDp: Float, heightDp: Float, density: Float, insets: FloatArray) {
        NilkEvents.inRust {
            nativeResize(widthDp, heightDp, density, insets[0], insets[1], insets[2], insets[3])
        }
    }

    /**
     * Draws behind the status and navigation bars and the display cutout,
     * like Flutter: apps keep content clear of them with `SafeArea`. The
     * bars are transparent with dark icons, for Nilk's light default.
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
        if (Build.VERSION.SDK_INT >= 30) {
            w.setDecorFitsSystemWindows(false)
            val light = android.view.WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
                android.view.WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
            w.insetsController?.setSystemBarsAppearance(light, light)
        } else {
            var flags = android.view.View.SYSTEM_UI_FLAG_LAYOUT_STABLE or
                android.view.View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or
                android.view.View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION or
                android.view.View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR
            if (Build.VERSION.SDK_INT >= 26) {
                flags = flags or android.view.View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
            }
            w.decorView.systemUiVisibility = flags
        }
    }

    /** Called by the root [NilkView] once attached to the window. */
    fun onRootAttached() = NilkEvents.inRust { nativeRemeasure() }

    override fun onConfigurationChanged(newConfig: android.content.res.Configuration) {
        super.onConfigurationChanged(newConfig)
        NilkEvents.inRust { nativeRemeasure() }
    }

    /** Called from Rust (Backend::request_flush). */
    @Suppress("unused")
    fun requestFlush() {
        mainHandler.post {
            // Events that came in since the flush was asked for first.
            NilkEvents.drain()
            NilkEvents.inRust { nativeFlush() }
        }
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
    private external fun nativeResize(
        widthDp: Float, heightDp: Float, density: Float,
        left: Float, top: Float, right: Float, bottom: Float)
    private external fun nativeFlush()
    private external fun nativeBack(): Boolean
    private external fun nativeOpenUrl(url: String)
    private external fun nativeStop()
    private external fun nativeAppState(state: Int)
    private external fun nativeMemoryWarning()
    private external fun nativeSaveState(): ByteArray?
    private external fun nativeRestoreState(saved: ByteArray)

    private companion object {
        const val STATE_KEY = "dev.nilk.state"
        /** Launch extra: one JNI call per change and per event (to compare). */
        const val LEGACY_BRIDGE = "dev.nilk.legacyBridge"
        // As `AppState` in Rust.
        const val APP_ACTIVE = 0
        const val APP_INACTIVE = 1
        const val APP_BACKGROUND = 2
    }
}
