package dev.nilk

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.animation.DecelerateInterpolator
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toolbar
import kotlin.math.roundToInt

/** Navigation's native containers: sizes in dp, as Rust's. */
object NilkNav {
    /** A screen's header, below the status bar. */
    const val HEADER_DP = 56f
    /** The tab bar, above the navigation bar. */
    const val TAB_BAR_DP = 56f
    /** How long a push or pop takes. */
    const val DURATION_MS = 300L

    // `Transition` codes, as `nilk-android` sends them.
    const val NONE = 0
    const val PUSH = 1
    const val POP = 2

    const val DIVIDER = 0x1F000000

    /**
     * Where [screen] keeps its content clear of its header and its tab
     * bar: left, top, right, bottom in dp. `top` and `bottom` are the
     * window's unsafe area, which the header and the tab bar extend into.
     */
    @JvmStatic
    fun screenInsets(screen: View, top: Float, bottom: Float): FloatArray {
        val s = screen as? NilkScreen ?: return FloatArray(4)
        s.statusDp = top
        s.requestLayout()
        val tabs = s.parent as? NilkTabs
        tabs?.setBottom(bottom)
        return floatArrayOf(
            0f,
            if (s.header) top + HEADER_DP else 0f,
            0f,
            if (tabs != null) bottom + TAB_BAR_DP else 0f,
        )
    }

    @JvmStatic
    fun setStack(navigator: View, screens: Array<View>, transition: Int) =
        (navigator as NilkNavigator).setStack(screens, transition)

    fun dp(view: View, v: Float): Int = (v * view.resources.displayMetrics.density).roundToInt()

    /** [attr]'s colours in [ctx]'s theme, which follows dark mode. */
    fun themeColors(ctx: Context, attr: Int): ColorStateList? {
        val a = ctx.obtainStyledAttributes(intArrayOf(attr))
        try {
            return a.getColorStateList(0)
        } finally {
            a.recycle()
        }
    }

    /** [attr]'s colour in [ctx]'s theme (its default state's). */
    fun themeColor(ctx: Context, attr: Int): Int = themeColors(ctx, attr)?.defaultColor ?: 0

    /** The selected tab: indigo 500, or indigo 200 on the dark bar. */
    fun accent(ctx: Context): Int =
        if (NilkActivity.isNight(ctx)) 0xFF9FA8DA.toInt() else 0xFF3F51B5.toInt()

    /** [attr]'s drawable in [ctx]'s theme; null if it has none. */
    fun themeDrawable(ctx: Context, attr: Int): Drawable? {
        val a = ctx.obtainStyledAttributes(intArrayOf(attr))
        try {
            return a.getDrawable(0)
        } finally {
            a.recycle()
        }
    }
}

/**
 * A screen of a [NilkNavigator] or a tab of [NilkTabs]: Rust lays out its
 * content, below its [header] (an `android.widget.Toolbar`) if it has one.
 * Opaque, so the screen below it doesn't show through while it moves.
 */
class NilkScreen(context: Context) : NilkView(context) {
    var title: String? = null
        set(v) { field = v; bar?.title = v }
    var tabTitle: String? = null
        set(v) { field = v; (parent as? NilkTabs)?.refresh() }
    var header = false
        set(v) { field = v; updateBar() }
    var modal = false
        set(v) { field = v; updateBar() }
    /** Whether its header shows back: set by its navigator. */
    var canGoBack = false
        set(v) { field = v; updateBar() }
    /** The status bar above the header, in dp. */
    var statusDp = 0f
    private var bar: Toolbar? = null

    init {
        applyColors()
    }

    /** The title the tab bar shows. */
    val label: String get() = tabTitle ?: title ?: ""

    private fun updateBar() {
        if (!header) {
            bar?.let { removeView(it) }
            bar = null
            return
        }
        val t = bar ?: Toolbar(context).also {
            it.elevation = NilkNav.dp(this, 2f).toFloat()
            it.title = title
            it.setNavigationOnClickListener { _ -> (context as NilkActivity).goBack() }
            bar = it
            applyColors()
            // Last: Rust's children keep their indices.
            addView(it)
        }
        if (canGoBack) {
            t.navigationIcon = if (modal) {
                context.getDrawable(android.R.drawable.ic_menu_close_clear_cancel)
            } else {
                NilkNav.themeDrawable(context, android.R.attr.homeAsUpIndicator)
            }
            t.navigationContentDescription = if (modal) "Close" else "Back"
        } else {
            t.navigationIcon = null
        }
    }

    /** After a switch to or from dark mode: the theme's new colours. */
    fun themeChanged() {
        applyColors()
        // The back arrow is tinted when it is loaded.
        updateBar()
    }

    private fun applyColors() {
        val background = NilkNav.themeColor(context, android.R.attr.colorBackground)
        setBackgroundColor(background)
        bar?.let {
            it.setBackgroundColor(background)
            // Set, not left to the Toolbar: one made after a switch to dark
            // mode still drew its title in the light theme's colour.
            it.setTitleTextColor(NilkNav.themeColor(context, android.R.attr.textColorPrimary))
        }
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        bar?.let {
            val f = (it.layoutParams as? Frame) ?: Frame()
            val status = NilkNav.dp(this, statusDp)
            f.x = 0
            f.y = 0
            f.width = MeasureSpec.getSize(widthMeasureSpec)
            f.height = status + NilkNav.dp(this, NilkNav.HEADER_DP)
            it.setPadding(0, status, 0, 0)
            it.layoutParams = f
        }
        super.onMeasure(widthMeasureSpec, heightMeasureSpec)
    }
}

/**
 * A stack of [NilkScreen]s showing the top one. Pushes slide in from the
 * end, modals from the bottom; the screen below stays (hidden), keeping
 * its views. A popped screen is removed by Rust before [setStack] says it
 * was a pop: it stays drawn while it slides out.
 */
class NilkNavigator(context: Context) : NilkView(context) {
    private var stack: List<View> = emptyList()
    /** Removed screens still drawn, until they have slid out. */
    private val leaving = mutableSetOf<View>()
    private val animating = mutableSetOf<View>()
    /** A predictive back gesture is moving the top screen. */
    private var gesture = false
    private val ease = DecelerateInterpolator(2f)

    override fun removeView(view: View) {
        if (view === stack.lastOrNull()) {
            startViewTransition(view)
            leaving.add(view)
            // Not slid out by a pop (a replace or a reset): gone now.
            post { if (view !in animating) finishLeaving(view) }
        }
        super.removeView(view)
    }

    private fun finishLeaving(view: View) {
        if (leaving.remove(view)) endViewTransition(view)
        view.translationX = 0f
        view.translationY = 0f
    }

    private fun isModal(v: View) = (v as? NilkScreen)?.modal == true

    fun setStack(screens: Array<View>, transition: Int) {
        val old = stack.lastOrNull()
        val top = screens.lastOrNull() ?: return
        stack = screens.toList()
        for ((i, s) in screens.withIndex()) (s as? NilkScreen)?.canGoBack = i > 0
        val w = width.toFloat()
        val h = height.toFloat()
        val moving = gesture
        gesture = false
        for (s in screens) {
            s.animate().cancel()
            s.visibility = if (s === top) VISIBLE else INVISIBLE
            if (s !== top || !moving) {
                s.translationX = 0f
                s.translationY = 0f
            }
        }
        if (old == null || old === top || transition == NilkNav.NONE || w == 0f) {
            old?.let { finishLeaving(it) }
            return
        }
        old.animate().cancel()
        old.visibility = VISIBLE
        animating.add(old)
        val done = Runnable {
            animating.remove(old)
            if (old in leaving) {
                finishLeaving(old)
            } else {
                // Still in the stack, below the new top.
                if (old !== stack.lastOrNull()) old.visibility = INVISIBLE
                old.translationX = 0f
                old.translationY = 0f
            }
        }
        if (transition == NilkNav.PUSH) {
            if (isModal(top)) {
                top.translationY = h
                top.animate().translationY(0f).setInterpolator(ease).setDuration(NilkNav.DURATION_MS)
                    .withEndAction(done).start()
            } else {
                top.translationX = w
                top.animate().translationX(0f).setInterpolator(ease).setDuration(NilkNav.DURATION_MS).start()
                old.animate().translationX(-w * 0.3f).setInterpolator(ease)
                    .setDuration(NilkNav.DURATION_MS).withEndAction(done).start()
            }
        } else {
            if (isModal(old)) {
                old.animate().translationY(h).setInterpolator(ease).setDuration(NilkNav.DURATION_MS)
                    .withEndAction(done).start()
            } else {
                if (!moving) top.translationX = -w * 0.3f
                top.animate().translationX(0f).setInterpolator(ease).setDuration(NilkNav.DURATION_MS).start()
                old.animate().translationX(w).setInterpolator(ease).setDuration(NilkNav.DURATION_MS)
                    .withEndAction(done).start()
            }
        }
    }

    // Predictive back (Android 14+): the top screen follows the gesture,
    // the one below shows; if the gesture completes, Rust pops.

    private fun below(): View? = if (stack.size < 2) null else stack[stack.size - 2]

    fun backStarted() {
        val below = below() ?: return
        val top = stack.last()
        top.animate().cancel()
        below.animate().cancel()
        gesture = true
        below.visibility = VISIBLE
        if (!isModal(top)) below.translationX = -width * 0.3f
    }

    fun backProgressed(progress: Float) {
        if (!gesture) return
        val below = below() ?: return
        val top = stack.last()
        if (isModal(top)) {
            top.translationY = height * progress * 0.5f
        } else {
            top.translationX = width * progress
            below.translationX = -width * 0.3f * (1 - progress)
        }
    }

    fun backCancelled() {
        if (!gesture) return
        gesture = false
        val below = below() ?: return
        val top = stack.last()
        top.animate().translationX(0f).translationY(0f).setDuration(NilkNav.DURATION_MS / 2).start()
        below.animate().translationX(-width * 0.3f).setDuration(NilkNav.DURATION_MS / 2).withEndAction {
            below.visibility = INVISIBLE
            below.translationX = 0f
        }.start()
    }
}

/**
 * Tabs: Rust shows one [NilkScreen] (hiding the others, which keep their
 * views); a bottom bar, built from the screens' titles, selects one.
 */
class NilkTabs(context: Context) : NilkView(context) {
    var node = 0L
    var listening = false
    var selected = 0
        set(v) { field = v; refresh() }
    /** The navigation bar below the tab bar, in dp. */
    private var bottomDp = 0f
    private val bar = LinearLayout(context).apply {
        orientation = LinearLayout.HORIZONTAL
        setBackgroundColor(NilkNav.themeColor(context, android.R.attr.colorBackground))
        elevation = NilkNav.dp(this@NilkTabs, 8f).toFloat()
    }

    init {
        addView(bar)
    }

    fun setBottom(dp: Float) {
        if (dp != bottomDp) {
            bottomDp = dp
            requestLayout()
        }
    }

    private fun screens(): List<NilkScreen> =
        (0 until childCount).mapNotNull { getChildAt(it) as? NilkScreen }

    /** Rebuilds the bar's items. */
    fun refresh() {
        bar.removeAllViews()
        for ((i, s) in screens().withIndex()) {
            val item = TextView(context).apply {
                text = s.label
                gravity = Gravity.CENTER
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
                val on = i == selected
                setTextColor(
                    if (on) NilkNav.accent(context)
                    else NilkNav.themeColor(context, android.R.attr.textColorSecondary)
                )
                typeface = if (on) Typeface.DEFAULT_BOLD else Typeface.DEFAULT
                isSelected = on
                contentDescription = s.label
                val ripple = TypedValue()
                if (context.theme.resolveAttribute(
                        android.R.attr.selectableItemBackgroundBorderless, ripple, true)
                ) {
                    setBackgroundResource(ripple.resourceId)
                }
                setOnClickListener {
                    if (listening && i != selected) {
                        NilkEvents.send(node, NilkEvents.TAB_SELECTED, i.toFloat())
                    }
                }
            }
            bar.addView(item, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f))
        }
    }

    /** After a switch to or from dark mode: the theme's new colours. */
    fun themeChanged() {
        bar.setBackgroundColor(NilkNav.themeColor(context, android.R.attr.colorBackground))
        refresh()
    }

    override fun onViewAdded(child: View) {
        super.onViewAdded(child)
        if (child is NilkScreen) refresh()
    }

    override fun onViewRemoved(child: View) {
        super.onViewRemoved(child)
        if (child is NilkScreen) refresh()
    }

    override fun addView(child: View, index: Int) {
        // Rust's children go below the bar, whatever their index.
        val i = if (child !== bar && (index < 0 || index >= childCount)) childCount - 1 else index
        super.addView(child, if (child === bar) -1 else i.coerceAtLeast(0))
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val f = (bar.layoutParams as? Frame) ?: Frame()
        val bottom = NilkNav.dp(this, bottomDp)
        val height = NilkNav.dp(this, NilkNav.TAB_BAR_DP) + bottom
        f.x = 0
        f.y = MeasureSpec.getSize(heightMeasureSpec) - height
        f.width = MeasureSpec.getSize(widthMeasureSpec)
        f.height = height
        bar.setPadding(0, 0, 0, bottom)
        bar.layoutParams = f
        super.onMeasure(widthMeasureSpec, heightMeasureSpec)
    }
}
