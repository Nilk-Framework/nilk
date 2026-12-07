package dev.nilk

import android.app.Activity
import android.content.pm.PackageManager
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
        System.loadLibrary(libraryName())
        nativeStart(this)
    }

    override fun onDestroy() {
        mainHandler.removeCallbacksAndMessages(null)
        nativeStop()
        super.onDestroy()
    }

    /** Called from Rust (Backend::request_flush). */
    @Suppress("unused")
    fun requestFlush() {
        mainHandler.post { nativeFlush() }
    }

    /** The Rust library to load, from the `dev.nilk.lib` manifest entry. */
    private fun libraryName(): String =
        packageManager
            .getApplicationInfo(packageName, PackageManager.GET_META_DATA)
            .metaData
            .getString("dev.nilk.lib")!!

    private external fun nativeStart(activity: Activity)
    private external fun nativeFlush()
    private external fun nativeStop()
}
