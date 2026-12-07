package dev.nilk

import android.view.View

/**
 * Created by Rust for each view with a tap handler. JNI cannot implement a
 * Java interface by itself, so this class only forwards the click, with the
 * view's node id, to Rust.
 */
class NilkTapListener(private val nodeId: Long) : View.OnClickListener {
    override fun onClick(v: View) = nativeOnTap(nodeId)

    private external fun nativeOnTap(nodeId: Long)
}
