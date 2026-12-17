package dev.nilk

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.view.View
import android.widget.EditText
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Applies the command buffers Rust sends once per flush (one JNI call each):
 * the format is documented in `nilk_core::commands`. The views live here,
 * by node id, for as long as Rust keeps them; only the main thread touches
 * them. With the runtime on its own thread, buffers arrive through [post].
 */
object NilkCommands {
    private const val RESET = 0
    private const val NAME = 1
    private const val CREATE = 2
    private const val PROP = 3
    private const val STYLE = 4
    private const val TEXT = 5
    private const val TEXT_LAYOUT = 6
    private const val INSERT = 7
    private const val REMOVE = 8
    private const val FRAMES = 9
    private const val LISTEN = 10
    private const val DESTROY = 11
    private const val CONTENT_SIZE = 12
    private const val SCROLL_TO = 13
    private const val STACK = 14
    private const val BACK_TARGET = 15
    private const val MOUNT_ROOT = 16
    private const val REQUEST_FLUSH = 17

    /** Ints per text style, as `NilkView.applyText` takes them. */
    private const val STYLE_INTS = 16

    /** `EventKind` order (the wire's codes) to [NilkEvents] codes; -1: none. */
    private val EVENTS = intArrayOf(
        NilkEvents.PRESS, NilkEvents.TAP, NilkEvents.DOUBLE_TAP, NilkEvents.LONG_PRESS,
        NilkEvents.PAN_START, NilkEvents.PAN_UPDATE, NilkEvents.PAN_END,
        NilkEvents.TEXT_CHANGED, NilkEvents.TEXT_SUBMITTED, NilkEvents.SCROLL,
        NilkEvents.IMAGE_LOADED, -1, NilkEvents.NAVIGATOR_POPPED, NilkEvents.TAB_SELECTED,
        NilkEvents.DATE_CHANGED, NilkEvents.TIME_CHANGED,
    )

    private val views = HashMap<Long, View>()
    private val names = ArrayList<String>()
    private var scratch = ByteArray(256)
    private val main = Handler(Looper.getMainLooper())

    /**
     * The last event batch Rust had handled when it made the buffer being
     * applied ([NilkEvents.seq]); a text field edited after it keeps its
     * text (Rust will see the edit). Not threaded: Rust always has.
     */
    private var appliedSeq = Long.MAX_VALUE

    /** Forgets every view and name (the activity stopped). */
    @JvmStatic
    fun reset() {
        if (Looper.myLooper() != Looper.getMainLooper()) {
            // From the runtime's thread: after the buffers posted before.
            main.post { reset() }
            return
        }
        views.clear()
        names.clear()
    }

    /**
     * Called by Rust on the runtime's own thread at the end of each call:
     * the call's buffer ([bytes]), the last resize ([generation]) and event
     * batch ([seq]) it handled, whether its layout is final ([complete]: no
     * measurement missing), and whether Rust wants another flush ([again]).
     * The main thread applies the buffer, then measures controls [nodes]
     * (at most [widths] wide; negative: no limit) and [screens] (for the
     * safe area's [top] and [bottom]) and sends the results back.
     */
    @JvmStatic
    fun post(
        activity: NilkActivity, bytes: ByteArray, generation: Int, seq: Long,
        complete: Boolean, again: Boolean,
        nodes: LongArray, widths: FloatArray, screens: LongArray, top: Float, bottom: Float,
    ) {
        activity.framePosted()
        if (again) activity.requestFlush()
        main.post {
            activity.applyFrame(bytes, generation, seq, complete, nodes, widths, screens, top, bottom)
        }
    }

    /** Applies a buffer [post]ed by the runtime's thread (main thread). */
    fun applyPosted(activity: NilkActivity, bytes: ByteArray, seq: Long) {
        appliedSeq = seq
        try {
            apply(activity, ByteBuffer.wrap(bytes), bytes.size)
        } finally {
            appliedSeq = Long.MAX_VALUE
        }
    }

    /** [measureNode] for each of [nodes]; a node gone measures 0x0. */
    fun measureNodes(nodes: LongArray, widths: FloatArray): LongArray =
        LongArray(nodes.size) { i ->
            views[nodes[i]]?.let { NilkView.measure(it, widths[i]) } ?: 0L
        }

    /** [screenInsets] for each of [screens], four floats each. */
    fun screensInsets(screens: LongArray, top: Float, bottom: Float): FloatArray {
        val out = FloatArray(4 * screens.size)
        for (i in screens.indices) {
            val v = views[screens[i]] ?: continue
            NilkNav.screenInsets(v, top, bottom).copyInto(out, 4 * i)
        }
        return out
    }

    /** The view of node [id]. */
    @JvmStatic
    fun view(id: Long): View = views[id] ?: error("unknown node #$id")

    /**
     * `NilkView.measureText` for each of the [count] texts in the first
     * [length] bytes of [buf] (`nilk_core::commands::encode_texts`): their
     * sizes, packed as `measureText` returns them.
     */
    @JvmStatic
    fun measureTexts(context: Context, buf: ByteBuffer, length: Int, count: Int): LongArray {
        buf.order(ByteOrder.LITTLE_ENDIAN)
        buf.limit(length)
        val out = LongArray(count)
        for (i in 0 until count) {
            val t = textLayout(buf)
            val maxWidthDp = buf.float
            out[i] = NilkView.measureText(context, t.runs, t.families, t.styles, t.params, maxWidthDp)
        }
        return out
    }

    /** `NilkView.measure` for node [id]. */
    @JvmStatic
    fun measureNode(id: Long, maxWidthDp: Float): Long = NilkView.measure(view(id), maxWidthDp)

    /** `NilkNav.screenInsets` for screen [id]. */
    @JvmStatic
    fun screenInsets(id: Long, top: Float, bottom: Float): FloatArray =
        NilkNav.screenInsets(view(id), top, bottom)

    /** Applies the [length] bytes of commands in [buf], in order. */
    @JvmStatic
    fun apply(activity: NilkActivity, buf: ByteBuffer, length: Int) {
        buf.order(ByteOrder.LITTLE_ENDIAN)
        buf.limit(length)
        while (buf.hasRemaining()) {
            when (val op = buf.get().toInt()) {
                RESET -> {
                    names.clear()
                    views.clear()
                }
                NAME -> {
                    val i = buf.short.toInt() and 0xFFFF
                    check(i == names.size) { "prop names out of order" }
                    names.add(str(buf))
                }
                CREATE -> {
                    val id = buf.long
                    views[id] = NilkWidgets.create(activity, buf.get().toInt())
                }
                PROP -> {
                    val id = buf.long
                    val v = view(id)
                    val name = names[buf.short.toInt() and 0xFFFF]
                    when (val tag = buf.get().toInt()) {
                        0 -> NilkWidgets.setProp(v, name, 0, null, 0, false)
                        1 -> {
                            val value = str(buf)
                            // Typed into since Rust made this buffer: keep
                            // what the user typed; Rust answers that edit.
                            val stale = name == "value" && v is EditText &&
                                NilkEvents.editSeq(id) > appliedSeq
                            if (!stale) NilkWidgets.setProp(v, name, 1, value, 0, false)
                        }
                        2 -> NilkWidgets.setProp(v, name, 2, null, buf.long, false)
                        // Floats arrive as their bits (`Double.fromBits`).
                        3 -> NilkWidgets.setProp(v, name, 3, null,
                            buf.double.toRawBits(), false)
                        4 -> NilkWidgets.setProp(v, name, 4, null, 0, buf.get().toInt() != 0)
                        else -> error("bad prop tag $tag")
                    }
                }
                STYLE -> {
                    val v = view(buf.long)
                    when (val slot = buf.get().toInt()) {
                        0 -> v.setBackgroundColor(buf.int)
                        1 -> v.alpha = buf.float
                        2 -> {
                            val clip = buf.get().toInt() != 0
                            NilkView.setClip(v, clip, buf.float, buf.float, buf.float, buf.float)
                        }
                        3 -> {
                            val (ints, floats) = decoration(buf)
                            NilkView.setDecoration(v, ints, floats)
                        }
                        4 -> NilkView.setTransform(
                            v, buf.float, buf.float, buf.float, buf.float,
                            buf.float, buf.float, buf.float,
                        )
                        5 -> NilkView.setZIndex(v, buf.int)
                        6 -> {
                            val kind = buf.get().toInt()
                            if (kind == 2) {
                                val n = buf.int
                                val verbs = ByteArray(n)
                                val points = ArrayList<Float>()
                                for (i in 0 until n) {
                                    val verb = buf.get()
                                    verbs[i] = verb
                                    val count = when (verb.toInt()) {
                                        0, 1 -> 2
                                        2 -> 4
                                        3 -> 6
                                        else -> 0
                                    }
                                    repeat(count) { points.add(buf.float) }
                                }
                                NilkView.setClipShape(v, kind, verbs, points.toFloatArray())
                            } else {
                                NilkView.setClipShape(v, kind, null, null)
                            }
                        }
                        7 -> if (buf.get().toInt() != 0) {
                            val (ints, floats) = decoration(buf)
                            NilkView.setShaderMask(v, ints, floats)
                        } else {
                            NilkView.setShaderMask(v, null, null)
                        }
                        8 -> when (val kind = buf.get().toInt()) {
                            1 -> {
                                val color = buf.int
                                NilkView.setColorFilter(v, kind, color, buf.get().toInt(), null)
                            }
                            2 -> NilkView.setColorFilter(
                                v, kind, 0, 0, FloatArray(20) { buf.float })
                            else -> NilkView.setColorFilter(v, 0, 0, 0, null)
                        }
                        else -> error("bad style slot $slot")
                    }
                }
                TEXT -> {
                    val v = view(buf.long)
                    (v as NilkText).text = str(buf)
                }
                TEXT_LAYOUT -> {
                    val v = view(buf.long) as NilkText
                    val t = textLayout(buf)
                    NilkView.applyText(v, t.runs, t.families, t.styles, t.params)
                }
                INSERT -> {
                    val parent = view(buf.long)
                    val child = view(buf.long)
                    NilkWidgets.insert(parent, child, buf.int)
                }
                REMOVE -> {
                    val parent = view(buf.long)
                    NilkWidgets.remove(parent, view(buf.long))
                }
                FRAMES -> {
                    val n = buf.int
                    val list = arrayOfNulls<View>(n)
                    val frames = FloatArray(4 * n)
                    for (i in 0 until n) {
                        list[i] = view(buf.long)
                        for (k in 0 until 4) frames[4 * i + k] = buf.float
                    }
                    @Suppress("UNCHECKED_CAST")
                    NilkView.setFrames(list as Array<View>, frames)
                }
                LISTEN -> {
                    val id = buf.long
                    val kind = EVENTS[buf.get().toInt()]
                    val on = buf.get().toInt() != 0
                    if (kind >= 0) NilkWidgets.listen(view(id), id, kind, on)
                }
                DESTROY -> views.remove(buf.long)
                CONTENT_SIZE -> {
                    val v = view(buf.long)
                    NilkWidgets.setContentSize(v, buf.float, buf.float)
                }
                SCROLL_TO -> {
                    val v = view(buf.long)
                    NilkWidgets.scrollTo(v, buf.float, buf.get().toInt() != 0)
                }
                STACK -> {
                    val nav = view(buf.long)
                    val n = buf.int
                    val screens = Array(n) { view(buf.long) }
                    NilkNav.setStack(nav, screens, buf.get().toInt())
                }
                BACK_TARGET -> {
                    val target = if (buf.get().toInt() != 0) view(buf.long) else null
                    activity.setBackTarget(target)
                }
                MOUNT_ROOT -> {
                    val root = view(buf.long)
                    (root as NilkView).isRoot = true
                    activity.setContentView(root)
                }
                REQUEST_FLUSH -> activity.requestFlush()
                else -> error("bad command $op at byte ${buf.position() - 1}")
            }
        }
    }

    private fun str(buf: ByteBuffer): String {
        val n = buf.int
        if (n > scratch.size) scratch = ByteArray(maxOf(n, 2 * scratch.size))
        buf.get(scratch, 0, n)
        return String(scratch, 0, n, Charsets.UTF_8)
    }

    /** A text style as the [STYLE_INTS] ints `NilkView.applyText` takes, and its family. */
    private class Style(val ints: IntArray, val family: String?)

    private fun style(buf: ByteBuffer): Style {
        val mask = buf.short.toInt() and 0xFFFF
        val ints = IntArray(STYLE_INTS)
        // applyText's mask: the wire's bits without bit 7 (the family, kept
        // apart), so bit k says field k + 1 is set (the shadow, bit 10,
        // sets fields 11-14; the max font scale, bit 11, field 15).
        ints[0] = (mask and 0x7F) or ((mask shr 1) and 0xF80)
        if (mask and 1 != 0) ints[1] = buf.int
        if (mask and 2 != 0) ints[2] = buf.int // f32 bits
        if (mask and 4 != 0) ints[3] = buf.short.toInt() and 0xFFFF
        if (mask and 8 != 0) ints[4] = buf.get().toInt()
        if (mask and 16 != 0) ints[5] = buf.int // f32 bits
        if (mask and 32 != 0) ints[6] = buf.int // f32 bits
        if (mask and 64 != 0) ints[7] = buf.get().toInt()
        val family = if (mask and 128 != 0) str(buf) else null
        if (mask and 256 != 0) ints[8] = buf.int // f32 bits
        if (mask and 512 != 0) ints[9] = buf.int
        if (mask and 1024 != 0) ints[10] = buf.get().toInt()
        if (mask and 2048 != 0) {
            ints[11] = buf.int
            for (k in 12..14) ints[k] = buf.int // f32 bits: dx, dy, blur
        }
        if (mask and 4096 != 0) ints[15] = buf.int // f32 bits
        return Style(ints, family)
    }

    /** [run] over [base]: each field the run sets wins (`TextStyle::merge`). */
    private fun merge(base: Style, run: Style): Style {
        val out = base.ints.copyOf()
        val mask = run.ints[0]
        for (k in 0 until 10) {
            if (mask and (1 shl k) != 0) out[k + 1] = run.ints[k + 1]
        }
        if (mask and (1 shl 10) != 0) run.ints.copyInto(out, 11, 11, 15)
        if (mask and (1 shl 11) != 0) out[15] = run.ints[15]
        out[0] = base.ints[0] or mask
        return Style(out, run.family ?: base.family)
    }

    private class Text(
        val runs: Array<String>, val families: Array<String?>,
        val styles: IntArray, val params: IntArray,
    )

    private fun textLayout(buf: ByteBuffer): Text {
        val base = style(buf)
        val n = buf.int
        val runs = arrayOfNulls<String>(n)
        val families = arrayOfNulls<String>(n + 1)
        val styles = IntArray((n + 1) * STYLE_INTS)
        base.ints.copyInto(styles, 0)
        families[0] = base.family
        for (i in 0 until n) {
            runs[i] = str(buf)
            val effective = merge(base, style(buf))
            effective.ints.copyInto(styles, (i + 1) * STYLE_INTS)
            families[i + 1] = effective.family
        }
        val align = buf.get().toInt()
        val hasMax = buf.get().toInt() != 0
        val max = buf.int
        val overflow = buf.get().toInt()
        val softWrap = buf.get().toInt()
        buf.get() // width basis: not used by Android's text views
        val maxLines = if (hasMax) (if (max < 0) Int.MAX_VALUE else max) else 0
        @Suppress("UNCHECKED_CAST")
        return Text(runs as Array<String>, families, styles,
            intArrayOf(align, maxLines, overflow, softWrap))
    }

    /**
     * A decoration as the ints and floats [NilkDecoration] takes (the layout
     * `encode_decoration` documents); empty arrays when it paints nothing.
     */
    private fun decoration(buf: ByteBuffer): Pair<IntArray, FloatArray> {
        val mask = buf.get().toInt()
        val color = if (mask and 1 != 0) buf.int else null
        var begin = floatArrayOf(0f, 0f, 0f, 0f)
        var gradientColors = IntArray(0)
        var stops: FloatArray? = null
        // 0 linear (begin, end), 1 radial (centre, radius), 2 sweep
        // (centre, start and end angles).
        var kind = 0
        if (mask and 2 != 0) {
            kind = buf.get().toInt()
            begin = floatArrayOf(buf.float, buf.float, buf.float, buf.float)
            gradientColors = IntArray(buf.int) { buf.int }
            if (buf.get().toInt() != 0) stops = FloatArray(buf.int) { buf.float }
        }
        // Border::default(): every side black and 0 wide.
        val sideColors = IntArray(4) { 0xFF000000.toInt() }
        val sideWidths = FloatArray(4)
        val hasBorder = mask and 4 != 0
        if (hasBorder) {
            for (i in 0 until 4) {
                sideColors[i] = buf.int
                sideWidths[i] = buf.float
            }
        }
        val radii = if (mask and 8 != 0) {
            floatArrayOf(buf.float, buf.float, buf.float, buf.float)
        } else {
            FloatArray(4)
        }
        val shadows = buf.int
        val shadowColors = IntArray(shadows)
        val shadowFloats = FloatArray(4 * shadows)
        for (i in 0 until shadows) {
            shadowColors[i] = buf.int
            for (k in 0 until 4) shadowFloats[4 * i + k] = buf.float
        }

        // BoxDecoration::is_empty
        val transparent = color == null || (color ushr 24) == 0
        val noBorder = !hasBorder || sideWidths.all { it == 0f }
        if (transparent && (mask and 2 == 0) && noBorder && shadows == 0) {
            return Pair(IntArray(0), FloatArray(0))
        }

        val flags = (mask and 1) or (mask and 2) or (mask and 4) or (mask and 8) or (mask and 16) or
            (kind shl 5)
        val ints = IntArray(8 + gradientColors.size + shadows)
        ints[0] = flags
        ints[1] = color ?: 0
        ints[2] = gradientColors.size
        ints[3] = shadows
        sideColors.copyInto(ints, 4)
        gradientColors.copyInto(ints, 8)
        shadowColors.copyInto(ints, 8 + gradientColors.size)

        val n = gradientColors.size
        // LinearGradient::resolved_stops
        val resolved = if (stops != null && stops.size == n) stops else {
            FloatArray(n) { i -> if (n < 2) 0f else i.toFloat() / (n - 1) }
        }
        val floats = FloatArray(4 + 4 + 4 + (if (mask and 2 != 0) n else 0) + 4 * shadows)
        var at = 0
        for (r in radii) floats[at++] = r
        for (w in sideWidths) floats[at++] = w
        for (v in begin) floats[at++] = v
        if (mask and 2 != 0) for (s in resolved) floats[at++] = s
        for (v in shadowFloats) floats[at++] = v
        return Pair(ints, floats)
    }
}
