package dev.nilk.plugins.toast

import android.app.Activity
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.TypedValue
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost
import java.util.ArrayDeque
import kotlin.math.abs

/**
 * nilk-toast on Android: a Snackbar-style bar drawn with platform views and
 * laid over the window's decor view, so it needs neither AndroidX nor
 * Material, and outlives the app's own root view being replaced.
 *
 * One toast shows at a time; the rest wait in a queue. A toast leaves when
 * its time is up, when its action is tapped, when it is swiped away or when
 * `dismiss` is called. A toast whose action was not tapped reports
 * `action_dropped`, so the Rust side can let the action go.
 */
class ToastPlugin : NilkPlugin {
    override val channel = "nilk.toast"
    private lateinit var host: NilkPluginHost

    private class Item(
        val message: String,
        val durationSecs: Long,
        val actionLabel: String?,
        val actionId: Long?,
    )

    private val queue = ArrayDeque<Item>()
    private val main = Handler(Looper.getMainLooper())

    /** The toast on screen and the bar showing it. */
    private var current: Item? = null
    private var bar: View? = null
    private var tapped = false
    private val timeout = Runnable { hide() }

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    // Calls arrive on the main thread, where views are touched.
    override fun onCall(call: NilkCall) {
        when (call.method) {
            "show" -> {
                val args = call.args as? Map<*, *>
                if (args == null) {
                    call.error("decode", "show takes a toast")
                    return
                }
                queue.add(
                    Item(
                        message = args["message"] as? String ?: "",
                        durationSecs = (args["duration_secs"] as? Number)?.toLong() ?: 3L,
                        actionLabel = args["action_label"] as? String,
                        actionId = (args["action_id"] as? Number)?.toLong(),
                    )
                )
                call.success()
                showNext()
            }
            "dismiss" -> {
                hide()
                call.success()
            }
            else -> call.error("unimplemented", "nilk.toast has no method ${call.method}")
        }
    }

    private fun showNext() {
        if (current != null) return
        val activity = host.activity ?: return
        val item = queue.poll() ?: return
        val decor = activity.window?.decorView as? ViewGroup ?: run {
            drop(item)
            return
        }
        current = item
        tapped = false

        val view = build(activity, item)
        val params = FrameLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.WRAP_CONTENT,
            Gravity.BOTTOM,
        )
        val margin = dp(activity, 12f)
        params.setMargins(margin, 0, margin, margin + bottomInset(decor))
        decor.addView(view, params)
        bar = view

        // Slide up and fade in.
        view.alpha = 0f
        view.translationY = dp(activity, 24f).toFloat()
        view.animate().alpha(1f).translationY(0f).setDuration(180).start()

        if (item.durationSecs > 0) main.postDelayed(timeout, item.durationSecs * 1000)
    }

    /** Takes the current toast off screen, then shows the next one. */
    private fun hide() {
        val item = current ?: return
        val view = bar
        main.removeCallbacks(timeout)
        current = null
        bar = null
        if (!tapped) drop(item)
        if (view == null) {
            showNext()
            return
        }
        view.animate()
            .alpha(0f)
            .translationY(view.height.toFloat() / 2)
            .setDuration(150)
            .withEndAction {
                (view.parent as? ViewGroup)?.removeView(view)
                showNext()
            }
            .start()
    }

    /** Tells the Rust side an action will never run. */
    private fun drop(item: Item) {
        item.actionId?.let { host.emit(channel, "action_dropped", it) }
    }

    private fun build(activity: Activity, item: Item): View {
        val row = LinearLayout(activity)
        row.orientation = LinearLayout.HORIZONTAL
        row.gravity = Gravity.CENTER_VERTICAL
        row.minimumHeight = dp(activity, 48f)
        row.setPadding(dp(activity, 16f), dp(activity, 6f), dp(activity, 8f), dp(activity, 6f))
        // The bar is the inverse of the screen, as Material's snackbar is:
        // dark on a light app, light on a dark one.
        val night = activity.resources.configuration.uiMode and
            Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
        row.background = GradientDrawable().apply {
            setColor(if (night) Color.rgb(0xE6, 0xE1, 0xE5) else Color.rgb(0x32, 0x32, 0x32))
            cornerRadius = dp(activity, 8f).toFloat()
        }
        row.elevation = dp(activity, 6f).toFloat()
        // Screen readers read the message when it appears.
        row.accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE

        val text = TextView(activity)
        text.text = item.message
        text.setTextColor(if (night) Color.rgb(0x1C, 0x1B, 0x1F) else Color.WHITE)
        text.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
        text.maxLines = 3
        text.setPadding(0, dp(activity, 8f), dp(activity, 8f), dp(activity, 8f))
        row.addView(text, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))

        val label = item.actionLabel
        val id = item.actionId
        if (label != null && id != null) {
            val action = TextView(activity)
            action.text = label.uppercase()
            action.setTextColor(
                if (night) Color.rgb(0x1A, 0x5F, 0xC8) else Color.rgb(0x8A, 0xB4, 0xF8)
            )
            action.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            action.typeface = android.graphics.Typeface.DEFAULT_BOLD
            action.gravity = Gravity.CENTER
            action.minWidth = dp(activity, 48f)
            action.minHeight = dp(activity, 48f)
            action.setPadding(dp(activity, 8f), 0, dp(activity, 8f), 0)
            action.isClickable = true
            action.isFocusable = true
            val ripple = TypedValue()
            if (activity.theme.resolveAttribute(
                    android.R.attr.selectableItemBackground, ripple, true
                )
            ) {
                action.setBackgroundResource(ripple.resourceId)
            }
            action.setOnClickListener {
                if (current === item && !tapped) {
                    tapped = true
                    host.emit(channel, "action_tapped", id)
                    hide()
                }
            }
            row.addView(action)
        }

        swipeToDismiss(row, item)
        return row
    }

    /** A sideways or downward fling takes the toast away. */
    private fun swipeToDismiss(view: View, item: Item) {
        var startX = 0f
        var startY = 0f
        view.setOnTouchListener { v, e ->
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    startX = e.rawX
                    startY = e.rawY
                    main.removeCallbacks(timeout)
                    true
                }
                MotionEvent.ACTION_MOVE -> {
                    v.translationX = e.rawX - startX
                    v.translationY = maxOf(0f, e.rawY - startY)
                    v.alpha = 1f - minOf(0.8f, abs(v.translationX) / v.width)
                    true
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    val far = abs(v.translationX) > v.width / 3f || v.translationY > v.height / 2f
                    if (far && current === item) {
                        hide()
                    } else {
                        v.animate().translationX(0f).translationY(0f).alpha(1f)
                            .setDuration(120).start()
                        if (current === item && item.durationSecs > 0) {
                            main.postDelayed(timeout, item.durationSecs * 1000)
                        }
                    }
                    true
                }
                else -> false
            }
        }
    }

    /** The height of the navigation bar or gesture area at the bottom. */
    private fun bottomInset(decor: View): Int {
        val insets = decor.rootWindowInsets ?: return 0
        return if (Build.VERSION.SDK_INT >= 30) {
            insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.ime()).bottom
        } else {
            @Suppress("DEPRECATION")
            insets.systemWindowInsetBottom
        }
    }

    private fun dp(activity: Activity, value: Float): Int =
        TypedValue.applyDimension(
            TypedValue.COMPLEX_UNIT_DIP, value, activity.resources.displayMetrics
        ).toInt()
}
