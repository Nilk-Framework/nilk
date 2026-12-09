package dev.nilk

import android.graphics.BlurMaskFilter
import android.graphics.Canvas
import android.graphics.ColorFilter
import android.graphics.LinearGradient
import android.graphics.Matrix
import android.graphics.Outline
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PixelFormat
import android.graphics.RadialGradient
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.SweepGradient
import android.graphics.drawable.Drawable
import kotlin.math.max
import kotlin.math.min

/**
 * Paints a `BoxDecoration` as a view's background: shadows (in order, under
 * the box), the fill (gradient or color), then the border. Shadows draw
 * outside the bounds; [NilkView] doesn't clip its children, so they show.
 *
 * Decoded from the arrays Rust sends (`encode_decoration`); lengths in dp
 * are converted with [density].
 */
class NilkDecoration(density: Float, ints: IntArray, floats: FloatArray) : Drawable() {
    private val flags = ints[0]
    private val color = ints[1]
    private val gradientColors: IntArray
    private val shadowColors: IntArray
    private val borderColors = IntArray(4) { ints[4 + it] }
    private val radii = FloatArray(4) { floats[it] * density }
    /** Top, right, bottom, left. */
    private val widths = FloatArray(4) { floats[4 + it] * density }
    private val begin = floatArrayOf(floats[8], floats[9])
    private val end = floatArrayOf(floats[10], floats[11])
    private val stops: FloatArray
    /** dx, dy, blur, spread per shadow, in pixels. */
    private val shadows: FloatArray

    init {
        val colors = ints[2]
        val count = ints[3]
        gradientColors = IntArray(colors) { ints[8 + it] }
        shadowColors = IntArray(count) { ints[8 + colors + it] }
        stops = FloatArray(colors) { floats[12 + it] }
        shadows = FloatArray(count * 4) { floats[12 + colors + it] * density }
    }

    private val hasColor get() = flags and 1 != 0
    private val hasGradient get() = flags and 2 != 0
    private val hasBorder get() = flags and 4 != 0
    private val hasRadius get() = flags and 8 != 0
    private val isCircle get() = flags and 16 != 0
    /** 0 linear, 1 radial, 2 sweep. */
    private val gradientKind get() = (flags shr 5) and 3

    /** The gradient over [b] (at least two colors). */
    private fun gradientShader(b: RectF): Shader {
        fun x(a: Float) = b.centerX() + a * b.width() / 2
        fun y(a: Float) = b.centerY() + a * b.height() / 2
        return when (gradientKind) {
            1 -> RadialGradient(
                x(begin[0]), y(begin[1]),
                // A fraction of the shorter side.
                max(0.01f, end[0] * min(b.width(), b.height())),
                gradientColors, stops, Shader.TileMode.CLAMP)
            2 -> {
                // Clockwise from 3 o'clock, like Android's; a partial
                // sweep is its stops squeezed into the arc, turned to
                // start at the start angle.
                val cx = x(begin[0])
                val cy = y(begin[1])
                val arc = (end[1] - end[0]) / 360f
                val positions = FloatArray(stops.size) { (stops[it] * arc).coerceIn(0f, 1f) }
                SweepGradient(cx, cy, gradientColors, positions).apply {
                    setLocalMatrix(Matrix().apply { setRotate(end[0], cx, cy) })
                }
            }
            else -> LinearGradient(
                x(begin[0]), y(begin[1]), x(end[0]), y(end[1]),
                gradientColors, stops, Shader.TileMode.CLAMP)
        }
    }

    /**
     * Keeps what is drawn under it in a [w] by [h] box only where the
     * gradient is opaque (`ShaderMask`): drawn into a layer, with DST_IN.
     */
    fun drawMask(canvas: Canvas, w: Float, h: Float) {
        val p = Paint(Paint.ANTI_ALIAS_FLAG)
        p.xfermode = android.graphics.PorterDuffXfermode(android.graphics.PorterDuff.Mode.DST_IN)
        val b = RectF(0f, 0f, w, h)
        when {
            gradientColors.size >= 2 -> p.shader = gradientShader(b)
            gradientColors.size == 1 -> p.color = gradientColors[0]
            else -> return
        }
        canvas.drawRect(b, p)
    }

    /** Whether a shadow is blurred (needs a software layer before API 28). */
    val hasBlur: Boolean get() = (0 until shadowColors.size).any { shadows[4 * it + 2] > 0f }

    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)

    /** The decoration's shape in [r], with corner radii grown by [grow]. */
    private fun shape(r: RectF, grow: Float): Path {
        val p = Path()
        when {
            isCircle -> p.addCircle(r.centerX(), r.centerY(), min(r.width(), r.height()) / 2, Path.Direction.CW)
            hasRadius -> {
                val a = FloatArray(8) { max(0f, radii[it / 2] + grow) }
                p.addRoundRect(r, a, Path.Direction.CW)
            }
            else -> p.addRect(r, Path.Direction.CW)
        }
        return p
    }

    override fun draw(canvas: Canvas) {
        val b = RectF(bounds)

        for (i in shadowColors.indices) {
            val dx = shadows[4 * i]
            val dy = shadows[4 * i + 1]
            val blur = shadows[4 * i + 2]
            val spread = shadows[4 * i + 3]
            paint.reset()
            paint.isAntiAlias = true
            paint.color = shadowColors[i]
            // Like Flutter, the blur radius converts to sigma as
            // radius * 0.57735 + 0.5, which BlurMaskFilter does too.
            if (blur > 0f) paint.maskFilter = BlurMaskFilter(blur, BlurMaskFilter.Blur.NORMAL)
            val r = RectF(b)
            r.offset(dx, dy)
            r.inset(-spread, -spread)
            canvas.drawPath(shape(r, spread), paint)
        }

        paint.reset()
        paint.isAntiAlias = true
        if (hasGradient && gradientColors.size >= 2) {
            paint.shader = gradientShader(b)
            canvas.drawPath(shape(b, 0f), paint)
        } else if (hasGradient && gradientColors.size == 1) {
            paint.color = gradientColors[0]
            canvas.drawPath(shape(b, 0f), paint)
        } else if (hasColor) {
            paint.color = color
            canvas.drawPath(shape(b, 0f), paint)
        }

        if (hasBorder) drawBorder(canvas, b)
    }

    private fun drawBorder(canvas: Canvas, b: RectF) {
        paint.reset()
        paint.isAntiAlias = true
        val uniform = widths.all { it == widths[0] } && borderColors.all { it == borderColors[0] }
        if (uniform) {
            val w = widths[0]
            if (w <= 0f) return
            paint.style = Paint.Style.STROKE
            paint.strokeWidth = w
            paint.color = borderColors[0]
            val r = RectF(b)
            r.inset(w / 2, w / 2)
            canvas.drawPath(shape(r, -w / 2), paint)
            return
        }
        // Uneven sides: a trapezoid per side, clipped to the shape.
        val (t, rt, bt, l) = widths.toList()
        canvas.save()
        canvas.clipPath(shape(b, 0f))
        paint.style = Paint.Style.FILL
        fun side(i: Int, vararg xy: Float) {
            if (widths[i] <= 0f) return
            val p = Path()
            p.moveTo(xy[0], xy[1])
            for (k in 2 until xy.size step 2) p.lineTo(xy[k], xy[k + 1])
            p.close()
            paint.color = borderColors[i]
            canvas.drawPath(p, paint)
        }
        side(0, b.left, b.top, b.right, b.top, b.right - rt, b.top + t, b.left + l, b.top + t)
        side(1, b.right, b.top, b.right, b.bottom, b.right - rt, b.bottom - bt, b.right - rt, b.top + t)
        side(2, b.left, b.bottom, b.right, b.bottom, b.right - rt, b.bottom - bt, b.left + l, b.bottom - bt)
        side(3, b.left, b.top, b.left, b.bottom, b.left + l, b.bottom - bt, b.left + l, b.top + t)
        canvas.restore()
    }

    override fun getOutline(outline: Outline) {
        val b = bounds
        when {
            isCircle -> {
                val r = min(b.width(), b.height()) / 2
                outline.setOval(b.centerX() - r, b.centerY() - r, b.centerX() + r, b.centerY() + r)
            }
            hasRadius -> outline.setRoundRect(b, radii.max())
            else -> outline.setRect(b)
        }
    }

    override fun setAlpha(alpha: Int) {}
    override fun setColorFilter(colorFilter: ColorFilter?) {}
    @Deprecated("Deprecated in Java")
    override fun getOpacity(): Int = PixelFormat.TRANSLUCENT
}
