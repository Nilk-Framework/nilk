package dev.nilk

import android.content.Context
import android.graphics.Canvas
import android.graphics.DashPathEffect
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
    /** A child's frame, in physical pixels, and its drawing order. */
    class Frame : LayoutParams(0, 0) {
        var x = 0
        var y = 0
        /** `StyleProp::ZIndex`: higher draws (and takes touches) on top. */
        var z = 0
    }

    /** A `ShapePath` (verbs, points) clipped on the canvas, before API 33. */
    var canvasClip: Pair<ByteArray, FloatArray>? = null

    /** A `ShaderMask`: its gradient, drawn over the view with DST_IN. */
    var shaderMask: NilkDecoration? = null

    /**
     * A view group without a background skips [draw] (it goes straight to
     * dispatchDraw): not while [draw] has a clip or mask to apply.
     */
    fun drawsEffects() {
        setWillNotDraw(canvasClip == null && shaderMask == null && background == null)
        invalidate()
    }

    override fun draw(canvas: android.graphics.Canvas) {
        val clip = canvasClip
        val mask = shaderMask
        if (clip == null && mask == null) {
            super.draw(canvas)
            return
        }
        val saved = if (mask != null) {
            canvas.saveLayer(0f, 0f, width.toFloat(), height.toFloat(), null)
        } else {
            canvas.save()
        }
        if (clip != null) canvas.clipPath(shapePath(clip.first, clip.second, width, height))
        super.draw(canvas)
        mask?.drawMask(canvas, width.toFloat(), height.toFloat())
        canvas.restoreToCount(saved)
    }

    /** Children by drawing order, while one has a z index (else null). */
    private var zOrder: IntArray? = null

    /** A child's z index changed, or a child with one came or went. */
    private fun zChanged() {
        zOrder = null
        val any = (0 until childCount).any { (getChildAt(it).layoutParams as? Frame)?.z != 0 }
        // Touches follow the drawing order too.
        isChildrenDrawingOrderEnabled = any
        invalidate()
    }

    override fun onViewAdded(child: View) {
        super.onViewAdded(child)
        if (isChildrenDrawingOrderEnabled || (child.layoutParams as? Frame)?.z != 0) zChanged()
    }

    override fun onViewRemoved(child: View) {
        super.onViewRemoved(child)
        if (isChildrenDrawingOrderEnabled) zChanged()
    }

    override fun getChildDrawingOrder(childCount: Int, drawingPosition: Int): Int {
        val order = zOrder?.takeIf { it.size == childCount }
            ?: (0 until childCount)
                .sortedBy { (getChildAt(it).layoutParams as? Frame)?.z ?: 0 } // stable
                .toIntArray()
                .also { zOrder = it }
        return order[drawingPosition]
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
         * Moves, scales and rotates [view] around its centre as drawn
         * (`StyleProp::Transform`); translations in dp, angles in degrees.
         */
        @JvmStatic
        fun setTransform(
            view: View, tx: Float, ty: Float, sx: Float, sy: Float,
            r: Float, rx: Float, ry: Float,
        ) {
            val d = view.resources.displayMetrics.density
            view.translationX = tx * d
            view.translationY = ty * d
            view.scaleX = sx
            view.scaleY = sy
            view.rotation = r
            view.rotationX = rx
            view.rotationY = ry
            // A 3D turn seen from about as far as on iOS (React Native's
            // choice too).
            if (rx != 0f || ry != 0f) view.cameraDistance = 8000f * d
        }

        /** Drawing order among [view]'s siblings (`StyleProp::ZIndex`). */
        @JvmStatic
        fun setZIndex(view: View, z: Int) {
            val f = (view.layoutParams as? Frame) ?: Frame().also { view.layoutParams = it }
            if (f.z == z) return
            f.z = z
            (view.parent as? NilkView)?.zChanged()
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
         * Clips [view] and its children to a `ClipShape`: [kind] 0 none,
         * 1 oval, 2 a path of [verbs] (0 move, 1 line, 2 quad, 3 cubic,
         * 4 close) with their [points] in fractions of the view's size (no
         * verbs: the whole view). Outlines clip paths only from API 33:
         * before that a [NilkView] clips its canvas (without anti-aliasing).
         */
        @JvmStatic
        fun setClipShape(view: View, kind: Int, verbs: ByteArray?, points: FloatArray?) {
            (view as? NilkView)?.canvasClip = null
            when {
                kind == 0 -> {
                    view.clipToOutline = false
                    view.outlineProvider = ViewOutlineProvider.BACKGROUND
                }
                kind == 1 -> {
                    view.outlineProvider = object : ViewOutlineProvider() {
                        override fun getOutline(v: View, o: Outline) {
                            o.setOval(0, 0, v.width, v.height)
                        }
                    }
                    view.clipToOutline = true
                }
                verbs == null || verbs.isEmpty() -> {
                    view.outlineProvider = object : ViewOutlineProvider() {
                        override fun getOutline(v: View, o: Outline) {
                            o.setRect(0, 0, v.width, v.height)
                        }
                    }
                    view.clipToOutline = true
                }
                Build.VERSION.SDK_INT >= 33 -> {
                    view.outlineProvider = object : ViewOutlineProvider() {
                        override fun getOutline(v: View, o: Outline) {
                            o.setPath(shapePath(verbs, points!!, v.width, v.height))
                        }
                    }
                    view.clipToOutline = true
                }
                else -> {
                    view.clipToOutline = false
                    view.outlineProvider = ViewOutlineProvider.BACKGROUND
                    (view as? NilkView)?.canvasClip = verbs to points!!
                }
            }
            view.invalidateOutline()
            (view as? NilkView)?.drawsEffects()
        }

        /** A `ShaderMask` (its gradient as a decoration) on [view]; null removes it. */
        @JvmStatic
        fun setShaderMask(view: View, ints: IntArray?, floats: FloatArray?) {
            val nv = view as? NilkView ?: return
            nv.shaderMask = if (ints == null || ints.isEmpty()) {
                null
            } else {
                NilkDecoration(view.resources.displayMetrics.density, ints, floats!!)
            }
            nv.drawsEffects()
        }

        /**
         * A `ColorFilter` on [view] and its children, as its layer's paint:
         * [kind] 0 none, 1 [color] blended with mode [mode] (Flutter's and
         * Android's `BlendMode` order), 2 a 5x4 [matrix].
         */
        @JvmStatic
        fun setColorFilter(view: View, kind: Int, color: Int, mode: Int, matrix: FloatArray?) {
            val filter: android.graphics.ColorFilter? = when (kind) {
                1 -> if (Build.VERSION.SDK_INT >= 29) {
                    android.graphics.BlendModeColorFilter(
                        color, android.graphics.BlendMode.values()[mode])
                } else {
                    android.graphics.PorterDuffColorFilter(color, porterDuff(mode))
                }
                2 -> android.graphics.ColorMatrixColorFilter(matrix!!)
                else -> null
            }
            if (filter == null) {
                view.setLayerType(View.LAYER_TYPE_NONE, null)
            } else {
                view.setLayerType(View.LAYER_TYPE_HARDWARE,
                    Paint().apply { colorFilter = filter })
            }
        }

        /** A `BlendMode` code as the closest PorterDuff mode (before API 29). */
        private fun porterDuff(mode: Int): android.graphics.PorterDuff.Mode {
            val m = android.graphics.PorterDuff.Mode::class.java.enumConstants!!
            fun named(n: String) = m.first { it.name == n }
            return when (mode) {
                in 0..11 -> named(listOf("CLEAR", "SRC", "DST", "SRC_OVER", "DST_OVER",
                    "SRC_IN", "DST_IN", "SRC_OUT", "DST_OUT", "SRC_ATOP", "DST_ATOP",
                    "XOR")[mode])
                12 -> named("ADD")
                13 -> named("MULTIPLY") // PorterDuff's MULTIPLY is Flutter's modulate.
                14 -> named("SCREEN")
                15 -> named("OVERLAY")
                16 -> named("DARKEN")
                17 -> named("LIGHTEN")
                else -> named("SRC_ATOP")
            }
        }

        /** A `ShapePath` scaled to a [w] by [h] pixel box. */
        fun shapePath(verbs: ByteArray, p: FloatArray, w: Int, h: Int): Path {
            val path = Path()
            val sx = w.toFloat()
            val sy = h.toFloat()
            var k = 0
            for (verb in verbs) {
                when (verb.toInt()) {
                    0 -> { path.moveTo(p[k] * sx, p[k + 1] * sy); k += 2 }
                    1 -> { path.lineTo(p[k] * sx, p[k + 1] * sy); k += 2 }
                    2 -> {
                        path.quadTo(p[k] * sx, p[k + 1] * sy, p[k + 2] * sx, p[k + 3] * sy)
                        k += 4
                    }
                    3 -> {
                        path.cubicTo(p[k] * sx, p[k + 1] * sy, p[k + 2] * sx, p[k + 3] * sy,
                            p[k + 4] * sx, p[k + 5] * sy)
                        k += 6
                    }
                    else -> path.close()
                }
            }
            return path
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
            val t = NilkText(context)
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
         * Gives [view] and its descendants the colours of its theme, except
         * colours the app set; text styled later defaults to them too. The
         * activity calls it before Rust starts, and after each switch to or
         * from dark mode.
         */
        fun applyTheme(view: View) {
            val colors = newText(view.context).textColors
            defaultColors = colors
            recolor(view, colors)
        }

        private fun recolor(view: View, colors: android.content.res.ColorStateList) {
            when (view) {
                is NilkScreen -> view.themeChanged()
                is NilkTabs -> view.themeChanged()
                is NilkText -> if (!view.appColor) view.setTextColor(colors)
                is NilkField -> view.themeChanged()
            }
            if (view is ViewGroup) {
                for (i in 0 until view.childCount) recolor(view.getChildAt(i), colors)
            }
        }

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
            (tv as? NilkText)?.appColor = base.color != null
            tv.typeface = typeface(base)
            tv.letterSpacing = (base.letterSpacing ?: 0f) / size
            if (base.height != null && Build.VERSION.SDK_INT >= 28) {
                tv.lineHeight = sp(ctx, base.height * size).roundToInt()
            } else {
                tv.setLineSpacing(0f, 1f)
            }
            tv.paintFlags = decorate(tv.paintFlags,
                if (base.drawsDecoration) 0 else base.decoration)
            val sh = base.shadow
            if (sh != null) {
                tv.setShadowLayer(shadowRadius(ctx, sh), sp(ctx, sh[0]), sp(ctx, sh[1]),
                    base.shadowColor)
            } else {
                tv.setShadowLayer(0f, 0f, 0f, 0)
            }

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
                base.wordSpacing == null && !base.drawsDecoration &&
                (0 until STYLE_INTS).all { styles[it] == styles[STYLE_INTS + it] }
            if (plain) {
                tv.text = runs[0]
            } else {
                val sb = SpannableStringBuilder()
                for (i in runs.indices) {
                    val start = sb.length
                    sb.append(runs[i])
                    val style = Style(styles, i + 1, families[i + 1])
                    sb.setSpan(RunSpan(ctx, style),
                        start, sb.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                    // After the RunSpan, which sets the letter spacing.
                    style.wordSpacing?.let { ws ->
                        val span = sp(ctx, ws)
                        for (k in start until sb.length) {
                            if (sb[k] == ' ') {
                                sb.setSpan(WordSpaceSpan(span), k, k + 1,
                                    Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                            }
                        }
                    }
                    if (style.drawsDecoration) {
                        sb.setSpan(DecorSpan(style.decoration, style.decorationColor,
                            style.decorationStyle, sp(ctx, style.size ?: DEFAULT_TEXT_SP)),
                            start, sb.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                    }
                }
                tv.text = sb
            }
        }

        private const val STYLE_INTS = 15

        /**
         * A text style decoded from ints: `[mask, color, size, weight,
         * italic, letter spacing, height, decoration, word spacing,
         * decoration color, decoration style, shadow color, shadow dx, dy,
         * blur]`, where mask bit `1 << k` says field `k + 1` is set (bit 10:
         * the whole shadow) and floats are their bits.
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
            val wordSpacing: Float? = if (has(7)) Float.fromBits(a[o + 8]) else null
            val decorationColor: Int? = if (has(8)) a[o + 9] else null
            val decorationStyle = if (has(9)) a[o + 10] else 0
            /** dx, dy and blur radius, in dp; its color is [shadowColor]. */
            val shadow: FloatArray? = if (has(10)) {
                floatArrayOf(Float.fromBits(a[o + 12]), Float.fromBits(a[o + 13]),
                    Float.fromBits(a[o + 14]))
            } else null
            val shadowColor = a[o + 11]
            /** Whether [NilkText] draws the decoration (the paint can't). */
            val drawsDecoration = decoration != 0 && (decorationColor != null || decorationStyle != 0)
        }

        private fun sp(ctx: Context, v: Float) =
            TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, v, ctx.resources.displayMetrics)

        /** A radius of 0 removes a shadow layer: a sharp shadow gets a tiny one. */
        private fun shadowRadius(ctx: Context, sh: FloatArray) = maxOf(0.01f, sp(ctx, sh[2]))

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

        /**
         * MIUI's variable system font, when the ROM is MIUI. MIUI swaps the
         * typeface of every paint drawing system text for this font at its
         * own weights (its bold is barely heavier than regular), except a
         * typeface made from a font file, which it leaves alone.
         */
        private val miuiFont: android.graphics.fonts.Font? by lazy {
            if (Build.VERSION.SDK_INT < 31) return@lazy null
            val miui = try {
                Class.forName("miui.util.TypefaceUtils"); true
            } catch (_: Throwable) {
                false
            }
            if (!miui) return@lazy null
            val p = Paint()
            p.typeface = Typeface.create("miui", Typeface.NORMAL)
            val glyphs = android.graphics.text.TextRunShaper
                .shapeTextRun("a", 0, 1, 0, 1, 0f, 0f, false, p)
            val font = if (glyphs.glyphCount() > 0) glyphs.getFont(0) else null
            font?.takeIf { f -> f.file != null && f.axes?.any { it.tag == "wght" } == true }
        }

        /** [weighted] typefaces by weight, made once each. */
        private val weightedFaces = java.util.concurrent.ConcurrentHashMap<Int, Typeface>()

        /**
         * The typeface for [s]: on MIUI, upright system text other than
         * regular is made from MIUI's font file with the 'wght' axis at its
         * weight (once each: making a typeface takes about 20 ms). The font
         * has no italic, so slanted text keeps the system's typeface.
         */
        private fun weighted(s: Style): Typeface {
            val base = typeface(s)
            if (s.weight == 400 || s.italic || s.family != null || Build.VERSION.SDK_INT < 31) {
                return base
            }
            val font = miuiFont ?: return base
            return weightedFaces.getOrPut(s.weight) { fromFile(font, s.weight) ?: base }
        }

        @android.annotation.TargetApi(31)
        private fun fromFile(font: android.graphics.fonts.Font, weight: Int): Typeface? {
            val axes = font.axes.orEmpty().filter { it.tag != "wght" }
                .map { "'${it.tag}' ${it.styleValue}" } + "'wght' $weight"
            return try {
                Typeface.Builder(font.file!!)
                    .setTtcIndex(font.ttcIndex)
                    .setFontVariationSettings(axes.joinToString(","))
                    .setWeight(weight)
                    .setFallback("sans-serif")
                    .build()
            } catch (_: Exception) {
                null
            }
        }

        private fun decorate(flags: Int, decoration: Int): Int {
            val cleared = flags and (Paint.UNDERLINE_TEXT_FLAG or Paint.STRIKE_THRU_TEXT_FLAG).inv()
            return cleared or when (decoration) {
                1 -> Paint.UNDERLINE_TEXT_FLAG
                2 -> Paint.STRIKE_THRU_TEXT_FLAG
                3 -> Paint.UNDERLINE_TEXT_FLAG or Paint.STRIKE_THRU_TEXT_FLAG
                else -> 0
            }
        }

        /** The effective style of one run of rich text. */
        private class RunSpan(ctx: Context, s: Style) : MetricAffectingSpan() {
            private val size = s.size ?: DEFAULT_TEXT_SP
            private val sizePx = sp(ctx, size)
            private val typeface = weighted(s)
            private val letterSpacing = (s.letterSpacing ?: 0f) / size
            private val color = s.color
            private val decoration = if (s.drawsDecoration) 0 else s.decoration
            private val shadow = s.shadow?.let {
                floatArrayOf(shadowRadius(ctx, it), sp(ctx, it[0]), sp(ctx, it[1]))
            }
            private val shadowColor = s.shadowColor

            override fun updateMeasureState(p: TextPaint) {
                p.textSize = sizePx
                p.typeface = typeface
                p.letterSpacing = letterSpacing
            }

            override fun updateDrawState(p: TextPaint) {
                updateMeasureState(p)
                color?.let { p.color = it }
                p.isUnderlineText = decoration == 1 || decoration == 3
                p.isStrikeThruText = decoration == 2 || decoration == 3
                shadow?.let { p.setShadowLayer(it[0], it[1], it[2], shadowColor) }
            }
        }

        /**
         * Extra space after a space character: letter spacing on it alone
         * (`Paint.setWordSpacing` needs API 34).
         */
        private class WordSpaceSpan(private val px: Float) : MetricAffectingSpan() {
            override fun updateMeasureState(p: TextPaint) {
                p.letterSpacing += px / p.textSize
            }

            override fun updateDrawState(p: TextPaint) = updateMeasureState(p)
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

/**
 * A text decoration the paint can't draw (a color of its own, or a double,
 * dotted, dashed or wavy line): [NilkText] draws it over its text.
 * [kind] is the decoration (1 underline, 2 line-through, 3 both), [style]
 * the line (0 solid, 1 double, 2 dotted, 3 dashed, 4 wavy), [sizePx] the
 * text size it is placed by.
 */
class DecorSpan(val kind: Int, val color: Int?, val style: Int, val sizePx: Float)

/** A TextView that also draws its [DecorSpan]s. */
class NilkText(context: Context) : TextView(context) {
    /** Its text has a `color`, which a switch to or from dark mode keeps. */
    var appColor = false
    private val linePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    private val path = Path()

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val text = text as? Spanned ?: return
        val spans = text.getSpans(0, text.length, DecorSpan::class.java)
        if (spans.isEmpty()) return
        val layout = layout ?: return
        canvas.save()
        canvas.translate((compoundPaddingLeft - scrollX).toFloat(),
            (extendedPaddingTop - scrollY).toFloat())
        for (span in spans) {
            val start = text.getSpanStart(span)
            val end = text.getSpanEnd(span)
            if (start >= end) continue
            // Skia's standard metrics: underline 1/9 em below the baseline,
            // strike 6/21 em above, both 1/18 em thick.
            val t = maxOf(1f, span.sizePx / 18f)
            linePaint.strokeWidth = t
            linePaint.color = span.color ?: currentTextColor
            linePaint.pathEffect = when (span.style) {
                2 -> DashPathEffect(floatArrayOf(0f, 2 * t), 0f)
                3 -> DashPathEffect(floatArrayOf(4 * t, 2 * t), 0f)
                else -> null
            }
            linePaint.strokeCap = if (span.style == 2) Paint.Cap.ROUND else Paint.Cap.BUTT
            for (line in layout.getLineForOffset(start)..layout.getLineForOffset(end - 1)) {
                val lineEnd = layout.getLineEnd(line)
                val s = maxOf(start, layout.getLineStart(line))
                var e = minOf(end, lineEnd)
                // Not under the spaces (or newline) a line breaks after.
                if (e == lineEnd) while (e > s && text[e - 1].isWhitespace()) e--
                if (e <= s) continue
                val x1 = layout.getPrimaryHorizontal(s)
                val x2 = if (e == lineEnd) layout.getLineRight(line) else layout.getPrimaryHorizontal(e)
                val left = minOf(x1, x2)
                val right = maxOf(x1, x2)
                val baseline = layout.getLineBaseline(line).toFloat()
                if (span.kind == 1 || span.kind == 3) {
                    drawLine(canvas, span.style, left, right, baseline + span.sizePx / 9f, t, 1f)
                }
                if (span.kind == 2 || span.kind == 3) {
                    drawLine(canvas, span.style, left, right, baseline - span.sizePx * 6f / 21f, t, -1f)
                }
            }
        }
        canvas.restore()
    }

    /** A line at [y]; a double one adds its second line away from the text ([away]). */
    private fun drawLine(canvas: Canvas, style: Int, left: Float, right: Float, y: Float,
                         t: Float, away: Float) {
        when (style) {
            1 -> {
                canvas.drawLine(left, y, right, y, linePaint)
                canvas.drawLine(left, y + away * 2 * t, right, y + away * 2 * t, linePaint)
            }
            4 -> {
                // Half waves 3t long, t high either side of the line.
                path.reset()
                path.moveTo(left, y)
                var x = left
                var up = true
                while (x < right) {
                    val next = minOf(right, x + 3 * t)
                    path.quadTo((x + next) / 2, if (up) y - 2 * t else y + 2 * t, next, y)
                    x = next
                    up = !up
                }
                canvas.drawPath(path, linePaint)
            }
            else -> canvas.drawLine(left, y, right, y, linePaint)
        }
    }
}
