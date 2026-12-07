package dev.nilk

import android.view.View

/**
 * Created by Rust for each tappable view. JNI cannot implement a Java
 * interface by itself, so this class only forwards the click to Rust.
 */
class NilkTapListener(private val viewId: Long) : View.OnClickListener {
    override fun onClick(v: View) = nativeOnTap(viewId)

    private external fun nativeOnTap(viewId: Long)
}
