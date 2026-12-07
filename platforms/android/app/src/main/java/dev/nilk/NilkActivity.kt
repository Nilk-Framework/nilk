package dev.nilk

import android.app.Activity
import android.os.Bundle

/** Thin shell: loads the Rust library and hands the Activity to it. */
class NilkActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        nativeStart(this)
    }

    override fun onDestroy() {
        nativeStop()
        super.onDestroy()
    }

    private external fun nativeStart(activity: Activity)
    private external fun nativeStop()

    companion object {
        init {
            System.loadLibrary("nilk_hello")
        }
    }
}
