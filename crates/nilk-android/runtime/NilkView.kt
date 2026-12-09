package dev.nilk

import android.content.Context
import android.graphics.Outline
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Typeface
import android.os.Build
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.TextPaint
import android.text.TextUtils
import android.text.style.MetricAffectingSpan
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.ViewOutlineProvider
import android.view.WindowInsets
import android.widget.TextView
import kotlin.math.ceil
import kotlin.math.roundToInt

/**
 * A container whose children are placed at frames computed by Rust (Taffy
 * layout); it does no layout of its own. Frames arrive in logical pixels
 * (dp) through [setFrames] and are converted to physical pixels here.
 *
 * The root instance reports its size to Rust from [onMeasure]. With the
 * runtime on the main thread, Rust lays out synchronously, so the first frame
 * drawn is already laid out; on its own thread, [NilkActivity] holds drawing
 * until the layout for the new size arrives.
 */
open class NilkView(context: Context) : ViewGroup(context) {
    /** Set on the root view by Rust (`mount_root`). */
    @JvmField
    var isRoot = false
    private var lastWidth = -1
    private var lastHeight = -1
    /** Safe-area insets (left, top, right, bottom) in dp; root only. */
    private var insets = FloatArray(4)
    /** The size of a scroll view's content in pixels (-1: as measured). */
    @JvmField
    var contentWidth = -1
    @JvmField
    var contentHeight = -1
    /** Gesture recognition (a `GestureDetector` widget), if listening. */
    private var gestures: NilkGestures? = null

    fun listen(node: Long, kind: Int, on: Boolean) {
        val g = gestures ?: NilkGestures(this, node).also { gestures = it }
        g.node = node
        g.set(kind, on)
        if (g.mask == 0) gestures = null
    }

    @android.annotation.SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(e: android.view.MotionEvent): Boolean =
        gestures?.onTouch(e) ?: super.onTouchEvent(e)

    init {
        // Children may draw outside their parent, as in Flutter; ClipRRect
        // clips explicitly (setClip).
        clipChildren = false
        clipToPadding = false
    }
    /** A child's frame, in physical pixels. */
    class Frame : LayoutParams(0, 0) {
        var x = 0
        var y = 0
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val w = if (contentWidth >= 0) contentWidth else MeasureSpec.getSize(widthMeasureSpec)
        val h = if (contentHeight >= 0) contentHeight else MeasureSpec.getSize(heightMeasureSpec)
        if (isRoot && (w != lastWidth || h != lastHeight)) {
            lastWidth = w
            lastHeight = h
            val d = resources.displayMetrics.density
            // Rust lays out (now, or on its thread) and updates the
            // children's frames.
            (context as NilkActivity).onRootResized(w / d, h / d, d, insets)
        }
        for (i in 0 until childCount) {
            val child = getChildAt(i)
            val f = child.layoutParams
            child.measure(
                MeasureSpec.makeMeasureSpec(f.width, MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(f.height, MeasureSpec.EXACTLY),
            )
        }
        setMeasuredDimension(w, h)
    }

    @Suppress("DEPRECATION")
    override fun onApplyWindowInsets(wi: WindowInsets): WindowInsets {
        if (!isRoot) return super.onApplyWindowInsets(wi)
        val px = if (Build.VERSION.SDK_INT >= 30) {
            val i = wi.getInsets(
                WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
            intArrayOf(i.left, i.top, i.right, i.bottom)
        } else {
            val c = if (Build.VERSION.SDK_INT >= 28) wi.displayCutout else null
            intArrayOf(
                maxOf(wi.systemWindowInsetLeft, c?.safeInsetLeft ?: 0),
                maxOf(wi.systemWindowInsetTop, c?.safeInsetTop ?: 0),
                maxOf(wi.systemWindowInsetRight, c?.safeInsetRight ?: 0),
                maxOf(wi.systemWindowInsetBottom, c?.safeInsetBottom ?: 0),
            )
        }
        val d = resources.displayMetrics.density
        val dp = FloatArray(4) { px[it] / d }
        if (!dp.contentEquals(insets)) {
            insets = dp
            // Report on the next measure pass, with the size.
            lastWidth = -1
            requestLayout()
        }
        return wi
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        if (isRoot) requestApplyInsets()
        // Views measured before they were attached (in onCreate) can render
        // text differently once attached (e.g. a system font applied by the
        // OEM): measure again before the first layout pass.
        if (isRoot) {
            fontChecks = 3
            (context as NilkActivity).onRootAttached()
        }
    }

    /** Draws left during which to check that text still measures the same. */
    private var fontChecks = 0

    override fun dispatchDraw(canvas: android.graphics.Canvas) {
        super.dispatchDraw(canvas)
        if (isRoot && fontChecks > 0) {
            fontChecks--
            checkFonts()
        }
    }

    override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
        super.onWindowFocusChanged(hasWindowFocus)
        if (isRoot && hasWindowFocus) checkFonts()
    }

    /**
     * The system font can change after views are measured (MIUI applies
     * its font after the first layout pass): if text no longer measures
     * as it did, measure everything again.
     */
    private fun checkFonts() {
        if (fontsChanged(context)) {
            fontChecks = 3
            relayoutText(this)
            post { (context as NilkActivity).onRootAttached() }
        }
    }

    /** Makes every TextView rebuild its text layout with the current font. */
    private fun relayoutText(v: View) {
        when (v) {
            // Setting the same text rebuilds the layout. Editable text keeps
            // its layout (re-setting it would move the cursor).
            is android.widget.EditText -> v.requestLayout()
            is TextView -> v.text = v.text
            is ViewGroup -> for (i in 0 until v.childCount) relayoutText(v.getChildAt(i))
        }
    }

    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        for (i in 0 until childCount) {
            val child = getChildAt(i)
            val f = child.layoutParams as? Frame ?: continue
            child.layout(f.x, f.y, f.x + f.width, f.y + f.height)
        }
    }

    override fun generateDefaultLayoutParams(): LayoutParams = Frame()
    override fun generateLayoutParams(p: LayoutParams?): LayoutParams = Frame()
    override fun checkLayoutParams(p: LayoutParams?): Boolean = p is Frame
    override fun shouldDelayChildPressedState(): Boolean = false

    companion object {
        /** Default text size in sp, matching Nilk's default `TextStyle`. */
        const val DEFAULT_TEXT_SP = 16f

        /**
         * Sets the frames of [views]: `frames` holds x, y, width, height in
         * dp for each view, in order. Positions are rounded to the nearest
         * pixel; sizes round up, so measured text never wraps early.
         */
        @JvmStatic
        fun setFrames(views: Array<View>, frames: FloatArray) {
            if (views.isEmpty()) return
            val d = views[0].resources.displayMetrics.density
            for (i in views.indices) {
                val v = views[i]
                val f = (v.layoutParams as? Frame) ?: Frame()
                f.x = (frames[4 * i] * d).roundToInt()
                f.y = (frames[4 * i + 1] * d).roundToInt()
                f.width = ceil(frames[4 * i + 2] * d - 0.01f).toInt().coerceAtLeast(0)
                f.height = ceil(frames[4 * i + 3] * d - 0.01f).toInt().coerceAtLeast(0)
                v.layoutParams = f // requests a layout pass
            }
        }

        /**
         * Clips [view] and its children to its bounds with these corner
         * radii in dp ([clip] false: no clipping). Different radii need API
         * 33; older versions use the largest one.
         */
        @JvmStatic
        fun setClip(view: View, clip: Boolean, tl: Float, tr: Float, br: Float, bl: Float) {
            if (!clip) {
                view.clipToOutline = false
                view.outlineProvider = ViewOutlineProvider.BACKGROUND
                return
            }
            val d = view.resources.displayMetrics.density
            val uniform = tl == tr && tr == br && br == bl
            view.outlineProvider = object : ViewOutlineProvider() {
                override fun getOutline(v: View, o: Outline) {
                    if (uniform || Build.VERSION.SDK_INT < 33) {
                        o.setRoundRect(0, 0, v.width, v.height, maxOf(tl, tr, br, bl) * d)
                    } else {
                        val radii = floatArrayOf(tl, tl, tr, tr, br, br, bl, bl)
                        for (i in radii.indices) radii[i] *= d
                        val path = Path()
                        path.addRoundRect(
                            RectF(0f, 0f, v.width.toFloat(), v.height.toFloat()),
                            radii, Path.Direction.CW)
                        o.setPath(path)
                    }
                }
            }
            view.clipToOutline = true
        }

        /**
         * Paints a `BoxDecoration` (encoded by Rust) as [view]'s background;
         * empty arrays remove it.
         */
        @JvmStatic
        fun setDecoration(view: View, ints: IntArray, floats: FloatArray) {
            if (ints.isEmpty()) {
                view.background = null
                return
            }
            val d = NilkDecoration(view.resources.displayMetrics.density, ints, floats)
            // Blurred shadows need a software layer before API 28.
            if (Build.VERSION.SDK_INT < 28 && d.hasBlur) {
                view.setLayerType(View.LAYER_TYPE_SOFTWARE, null)
            }
            view.background = d
        }

        /**
         * The TextView that measures text, per thread: the main thread's,
         * or the runtime's own thread's (where it is never attached to a
         * window, like the views `AsyncLayoutInflater` inflates off the
         * main thread), with the [fontGeneration] it was made in.
         */
        private val measurer = ThreadLocal<Pair<Int, TextView>>()
        /** Bumped by the main thread when fonts change: measurers are remade. */
        @Volatile
        private var fontGeneration = 0
        /** Width of [PROBE] when text was last measured (NaN: not yet). */
        @Volatile
        private var measuredProbe = Float.NaN
        private const val PROBE = "Mwil 0123"

        private fun probe(t: TextView) = android.text.Layout.getDesiredWidth(PROBE, t.paint)

        /** Whether text would now measure differently; resets the measurers if so. */
        fun fontsChanged(context: Context): Boolean {
            if (measuredProbe.isNaN() || probe(newText(context)) == measuredProbe) return false
            fontGeneration++
            measuredProbe = Float.NaN
            return true
        }

        /** A TextView configured like the ones Rust creates for `Text`. */
        @JvmStatic
        fun newText(context: Context): TextView {
            val t = TextView(context)
            t.setTextSize(TypedValue.COMPLEX_UNIT_SP, DEFAULT_TEXT_SP)
            return t
        }

        /**
         * Size of a text layout (encoded as for [applyText]) at most
         * [maxWidthDp] wide (negative: no limit), as two dp floats packed
         * into a long (width high).
         */
        @JvmStatic
        fun measureText(
            context: Context, runs: Array<String>, families: Array<String?>,
            styles: IntArray, params: IntArray, maxWidthDp: Float,
        ): Long {
            val generation = fontGeneration
            val tv = measurer.get()?.takeIf { it.first == generation }?.second
                ?: newText(context.applicationContext).also {
                    // TextView.setText reads its LayoutParams once it has been
                    // measured, and this one is never attached to a parent.
                    it.layoutParams = Frame()
                    measurer.set(generation to it)
                }
            applyText(tv, runs, families, styles, params)
            if (measuredProbe.isNaN()) measuredProbe = probe(newText(tv.context))
            return measure(tv, maxWidthDp)
        }

        /** Default text colors of a fresh TextView (to restore them). */
        @Volatile
        private var defaultColors: android.content.res.ColorStateList? = null

        /**
         * Sets everything about [tv]'s text, encoded by Rust (`text_args`):
         * the runs' texts; a font family per style (paragraph first, then
         * each run's effective style); those styles, [STYLE_INTS] ints each
         * (see [Style]); and align, max lines (0: none), overflow (0 clip,
         * 1 ellipsis, 2 visible), soft wrap (0/1).
         */
        @JvmStatic
        fun applyText(
            tv: TextView, runs: Array<String>, families: Array<String?>,
            styles: IntArray, params: IntArray,
        ) {
            val ctx = tv.context
            val base = Style(styles, 0, families[0])
            val size = base.size ?: DEFAULT_TEXT_SP
            tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, size)
            val colors = defaultColors ?: newText(ctx).textColors.also { defaultColors = it }
            if (base.color != null) tv.setTextColor(base.color) else tv.setTextColor(colors)
            tv.typeface = typeface(base)
            tv.letterSpacing = (base.letterSpacing ?: 0f) / size
            if (base.height != null && Build.VERSION.SDK_INT >= 28) {
                tv.lineHeight = sp(ctx, base.height * size).roundToInt()
            } else {
                tv.setLineSpacing(0f, 1f)
            }
            tv.paintFlags = decorate(tv.paintFlags, base.decoration)

            tv.gravity = Gravity.TOP or when (params[0]) {
                0 -> Gravity.LEFT
                1 -> Gravity.RIGHT
                2 -> Gravity.CENTER_HORIZONTAL
                5 -> Gravity.END
                else -> Gravity.START
            }
            if (Build.VERSION.SDK_INT >= 26) {
                @Suppress("WrongConstant")
                tv.justificationMode = if (params[0] == 3) {
                    android.text.Layout.JUSTIFICATION_MODE_INTER_WORD
                } else {
                    android.text.Layout.JUSTIFICATION_MODE_NONE
                }
            }
            tv.maxLines = if (params[1] > 0) params[1] else Int.MAX_VALUE
            tv.ellipsize = if (params[2] == 1) TextUtils.TruncateAt.END else null
            tv.setHorizontallyScrolling(params[3] == 0)

            // A weight, slant or family other than the default goes in a
            // span even for one run: some ROMs (MIUI) replace a TextView's
            // typeface with the system font after it is set.
            val plainFont = base.weight == 400 && !base.italic && base.family == null
            val plain = runs.size == 1 && families[1] == families[0] && plainFont &&
                (0 until STYLE_INTS).all { styles[it] == styles[STYLE_INTS + it] }
            if (plain) {
                tv.text = runs[0]
            } else {
                val sb = SpannableStringBuilder()
                for (i in runs.indices) {
                    val start = sb.length
                    sb.append(runs[i])
                    sb.setSpan(RunSpan(ctx, Style(styles, i + 1, families[i + 1])),
                        start, sb.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                }
                tv.text = sb
            }
        }

        private const val STYLE_INTS = 8

        /**
         * A text style decoded from ints: `[mask, color, size, weight,
         * italic, letter spacing, height, decoration]`, where mask bit
         * `1 << k` says field `k + 1` is set and floats are their bits.
         */
        private class Style(private val a: IntArray, index: Int, val family: String?) {
            private val o = index * STYLE_INTS
            private fun has(k: Int) = a[o] and (1 shl k) != 0
            val color: Int? = if (has(0)) a[o + 1] else null
            val size: Float? = if (has(1)) Float.fromBits(a[o + 2]) else null
            val weight: Int = if (has(2)) a[o + 3] else 400
            val italic = has(3) && a[o + 4] == 1
            val letterSpacing: Float? = if (has(4)) Float.fromBits(a[o + 5]) else null
            val height: Float? = if (has(5)) Float.fromBits(a[o + 6]) else null
            val decoration = if (has(6)) a[o + 7] else 0
        }

        private fun sp(ctx: Context, v: Float) =
            TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, v, ctx.resources.displayMetrics)

        private fun typeface(s: Style): Typeface {
            val family = s.family?.let { Typeface.create(it, Typeface.NORMAL) } ?: Typeface.DEFAULT
            return if (Build.VERSION.SDK_INT >= 28) {
                Typeface.create(family, s.weight, s.italic)
            } else {
                Typeface.create(family,
                    (if (s.weight >= 600) Typeface.BOLD else 0) or
                        (if (s.italic) Typeface.ITALIC else 0))
            }
        }

        private fun decorate(flags: Int, decoration: Int): Int {
            val cleared = flags and (Paint.UNDERLINE_TEXT_FLAG or Paint.STRIKE_THRU_TEXT_FLAG).inv()
            return cleared or when (decoration) {
                1 -> Paint.UNDERLINE_TEXT_FLAG
                2 -> Paint.STRIKE_THRU_TEXT_FLAG
                else -> 0
            }
        }

        /** The effective style of one run of rich text. */
        private class RunSpan(ctx: Context, s: Style) : MetricAffectingSpan() {
            private val size = s.size ?: DEFAULT_TEXT_SP
            private val sizePx = sp(ctx, size)
            private val typeface = typeface(s)
            private val letterSpacing = (s.letterSpacing ?: 0f) / size
            private val color = s.color
            private val decoration = s.decoration

            override fun updateMeasureState(p: TextPaint) {
                p.textSize = sizePx
                p.typeface = typeface
                p.letterSpacing = letterSpacing
            }

            override fun updateDrawState(p: TextPaint) {
                updateMeasureState(p)
                color?.let { p.color = it }
                p.isUnderlineText = decoration == 1
                p.isStrikeThruText = decoration == 2
            }
        }

        /** Natural size of [view] at most [maxWidthDp] wide, packed as above. */
        @JvmStatic
        fun measure(view: View, maxWidthDp: Float): Long {
            val d = view.resources.displayMetrics.density
            val widthSpec = if (maxWidthDp < 0f) {
                MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)
            } else {
                MeasureSpec.makeMeasureSpec(
                    (maxWidthDp * d).toInt(), MeasureSpec.AT_MOST)
            }
            // Skip View's measure cache: the content may have changed.
            view.forceLayout()
            view.measure(widthSpec, MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED))
            var width = view.measuredWidth.toFloat()
            // Wrapped text: TextView takes all the width it may; report the
            // widest line instead (Rust applies the width basis).
            val layout = (view as? TextView)?.layout
            if (layout != null && layout.lineCount > 1) {
                var widest = 0f
                for (i in 0 until layout.lineCount) widest = maxOf(widest, layout.getLineWidth(i))
                width = ceil(widest) + view.totalPaddingLeft + view.totalPaddingRight
            }
            val height = view.measuredHeight
            // Measuring rebuilt the view's layout (a TextView's text layout)
            // for its natural size. If its frame doesn't change, nothing
            // would measure it at the frame again: do it now.
            val f = view.layoutParams as? Frame
            if (f != null && view.isAttachedToWindow) {
                view.measure(
                    MeasureSpec.makeMeasureSpec(f.width, MeasureSpec.EXACTLY),
                    MeasureSpec.makeMeasureSpec(f.height, MeasureSpec.EXACTLY))
                view.requestLayout()
            }
            return pack(width / d, height / d)
        }

        private fun pack(w: Float, h: Float): Long =
            (java.lang.Float.floatToRawIntBits(w).toLong() shl 32) or
                (java.lang.Float.floatToRawIntBits(h).toLong() and 0xffffffffL)
    }
}
