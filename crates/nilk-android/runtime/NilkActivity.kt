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
        // A first guess at the window size; the root view reports the real
        // one from its first measure pass, before anything is drawn.
        val m = resources.displayMetrics
        NilkEvents.inRust {
            nativeStart(this, m.widthPixels / m.density, m.heightPixels / m.density, m.density)
        }
        if (Build.VERSION.SDK_INT >= 33) {
            // Apps targeting Android 16 get no onBackPressed: back comes here.
            onBackInvokedDispatcher.registerOnBackInvokedCallback(
                android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT
            ) {
                if (!NilkEvents.inRust { nativeBack() }) {
                    // What back does on Android 12+ without the app: the
                    // task goes to the background, the activity (and the
                    // app's state) stays.
                    moveTaskToBack(true)
                }
            }
        }
    }

    /** Back where the callback above isn't used: the navigators first. */
    @Deprecated("Android 13+ uses the OnBackInvokedCallback above")
    @Suppress("DEPRECATION")
    override fun onBackPressed() {
        // Not finish(): like Android 12+ does for launcher activities, the
        // task goes to the background and the app keeps its state.
        if (!NilkEvents.inRust { nativeBack() }) moveTaskToBack(true)
    }

    override fun onDestroy() {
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
        mainHandler.post { NilkEvents.inRust { nativeFlush() } }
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
    private external fun nativeStop()
}
