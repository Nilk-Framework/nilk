package dev.nilk

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Matrix
import android.graphics.Typeface
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.util.LruCache
import android.util.TypedValue
import android.view.GestureDetector
import android.view.MotionEvent
import android.view.VelocityTracker
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.MessageDigest
import java.util.concurrent.Executors
import kotlin.math.ceil
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * Events from native views to Rust, through one JNI entry point. Kinds
 * match `EVENT_*` in `nilk-android`; what `a`..`d` and `text` carry
 * depends on the kind (see [send]'s callers).
 *
 * Events are queued and cross to Rust together, in one `nativeEvents`
 * call per looper turn (and before each flush); text events go at once,
 * with whatever is queued before them.
 *
 * An event raised while Rust is running (a view reacting to a change Rust
 * just made) waits for the next turn, so calls into Rust never nest.
 */
object NilkEvents {
    const val PRESS = 0
    const val TAP = 1
    const val DOUBLE_TAP = 2
    const val LONG_PRESS = 3
    const val PAN_START = 4
    const val PAN_UPDATE = 5
    const val PAN_END = 6
    const val TEXT_CHANGED = 7
    const val TEXT_SUBMITTED = 8
    const val SCROLL = 9
    const val IMAGE_LOADED = 10
    const val IMAGE_FAILED = 11
    const val TAB_SELECTED = 12
    const val NAVIGATOR_POPPED = 13

    private var busy = 0
    private val main = Handler(Looper.getMainLooper())

    /** The number of the last batch sent to Rust. */
    var seq = 0L
        private set

    /** Per text field, the batch holding its last edit (see [editSeq]). */
    private val edits = HashMap<Long, Long>()

    /**
     * With the runtime on its own thread: asks it to take the batches sent
     * (they wait in Rust's queue). Null: Rust handles them in the call.
     */
    @Volatile
    var wake: (() -> Unit)? = null

    /** The batch holding the last edit of text field [node] (0: none). */
    fun editSeq(node: Long): Long = edits[node] ?: 0L

    /** Rust has handled every batch up to [handled]. */
    fun handled(handled: Long) {
        if (edits.isNotEmpty()) edits.values.removeAll { it <= handled }
    }

    /** Runs [f], a call into Rust. */
    inline fun <T> inRust(f: () -> T): T {
        enter()
        try {
            return f()
        } finally {
            leave()
        }
    }

    fun enter() { busy++ }
    fun leave() { busy-- }

    /**
     * The queued events, as `nativeEvents` reads them: per event the node
     * (8 bytes), kind (4), a..d (4 floats), and the text's UTF-8 length
     * (4; -1: none) and bytes. Little-endian. Rust reads [spare] (the last
     * batch) while new events go to [queue].
     */
    private var queue = newBuffer(4096)
    private var spare = newBuffer(4096)
    private var queued = 0
    private var drainPosted = false
    private val drainTask = Runnable {
        drainPosted = false
        drain()
    }

    private fun newBuffer(size: Int): ByteBuffer =
        ByteBuffer.allocateDirect(size).order(ByteOrder.LITTLE_ENDIAN)

    fun send(
        node: Long, kind: Int,
        a: Float = 0f, b: Float = 0f, c: Float = 0f, d: Float = 0f, text: String? = null,
    ) {
        val utf8 = text?.toByteArray(Charsets.UTF_8)
        val size = 8 + 4 + 16 + 4 + (utf8?.size ?: 0)
        if (queue.remaining() < size) {
            val bigger = newBuffer(maxOf(2 * queue.capacity(), queue.position() + size))
            queue.flip()
            bigger.put(queue)
            queue = bigger
        }
        queue.putLong(node).putInt(kind).putFloat(a).putFloat(b).putFloat(c).putFloat(d)
        if (utf8 == null) queue.putInt(-1) else queue.putInt(utf8.size).put(utf8)
        queued++
        // In the next batch.
        if (kind == TEXT_CHANGED) edits[node] = seq + 1
        if ((kind == TEXT_CHANGED || kind == TEXT_SUBMITTED) && busy == 0) {
            drain()
        } else if (!drainPosted) {
            drainPosted = true
            main.post(drainTask)
        }
    }

    /** Sends the queued events, if any, to Rust in one call. */
    fun drain() {
        if (queued == 0) return
        if (busy > 0) {
            if (!drainPosted) {
                drainPosted = true
                main.post(drainTask)
            }
            return
        }
        val batch = queue
        val count = queued
        queue = spare
        queue.clear()
        spare = batch
        queued = 0
        seq++
        inRust { nativeEvents(batch, batch.position(), count, seq) }
        wake?.invoke()
    }

    @JvmStatic
    private external fun nativeEvents(events: ByteBuffer, length: Int, count: Int, seq: Long)
}

/** Creates and updates the native views Rust asks for (`NodeKind`s). */
object NilkWidgets {
    // NodeKind codes, as `nilk-android` sends them.
    private const val VIEW = 0
    private const val TEXT = 1
    private const val BUTTON = 2
    private const val IMAGE = 3
    private const val TEXT_FIELD = 4
    private const val SCROLL_VIEW = 5
    private const val NAVIGATOR = 6
    private const val SCREEN = 7
    private const val TABS = 8

    // PropValue types.
    private const val UNSET = 0
    private const val STR = 1
    private const val INT = 2
    private const val BOOL = 4

    @JvmStatic
    fun create(ctx: Context, kind: Int): View = when (kind) {
        TEXT -> NilkView.newText(ctx)
        BUTTON -> NilkButton(ctx)
        IMAGE -> NilkImage(ctx)
        TEXT_FIELD -> NilkField(ctx)
        SCROLL_VIEW -> NilkScroll(ctx)
        NAVIGATOR -> NilkNavigator(ctx)
        SCREEN -> NilkScreen(ctx)
        TABS -> NilkTabs(ctx)
        else -> NilkView(ctx)
    }

    @JvmStatic
    fun setProp(view: View, name: String, type: Int, s: String?, i: Long, b: Boolean) {
        val unset = type == UNSET
        if (name == "hidden") {
            // Invisible views keep their layout and get no touches.
            view.visibility = if (!unset && b) View.INVISIBLE else View.VISIBLE
            return
        }
        when (view) {
            is NilkField -> when (name) {
                "value" -> view.setValue(if (unset) "" else s!!)
                "hint" -> view.hint = if (unset) null else s
                "obscure" -> view.setObscure(!unset && b)
                "keyboard" -> view.setKeyboard(if (unset) 0 else i.toInt())
                "action" -> view.setAction(if (unset) 0 else i.toInt())
                "max_lines" -> view.setLineCount(if (unset) 1 else i.toInt())
                "enabled" -> view.isEnabled = unset || b
                else -> view.setStyle(name, unset, s, i, b)
            }
            is NilkImage -> when (name) {
                "src" -> view.setSrc(if (unset) null else s)
                "fit" -> view.setFit(if (unset) NilkImage.SCALE_DOWN else i.toInt())
                // Flutter's `color` with BlendMode.srcIn.
                "tint" -> view.setTint(if (unset) null else i.toInt())
            }
            is NilkScreen -> when (name) {
                "title" -> view.title = if (unset) null else s
                "tab_title" -> view.tabTitle = if (unset) null else s
                "tab_icon" -> view.tabIcon = if (unset) null else s
                "tab_selected_icon" -> view.tabSelectedIcon = if (unset) null else s
                "header" -> view.header = !unset && b
                "modal" -> view.modal = !unset && b
                "presented" -> view.presented = !unset && b
            }
            is NilkTabs -> if (name == "selected") view.selected = if (unset) 0 else i.toInt()
            is NilkScroll -> if (name == "axis") view.setVertical(unset || i != 0L)
            is NilkButton -> when (name) {
                "label" -> view.label = if (unset) "" else s!!
                "enabled" -> view.isEnabled = unset || b
            }
        }
    }

    @JvmStatic
    fun listen(view: View, node: Long, kind: Int, on: Boolean) {
        when {
            kind == NilkEvents.PRESS ->
                view.setOnClickListener(if (on) View.OnClickListener {
                    NilkEvents.send(node, NilkEvents.PRESS)
                } else null)
            view is NilkTabs && kind == NilkEvents.TAB_SELECTED -> {
                view.node = node
                view.listening = on
            }
            // Android navigators don't pop by themselves: back goes to Rust.
            kind == NilkEvents.NAVIGATOR_POPPED -> {}
            view is NilkView -> view.listen(node, kind, on)
            view is NilkField -> view.listen(node, kind, on)
            view is NilkScroll -> { view.node = node; view.listening = on }
            view is NilkImage -> { view.node = node; view.listening = on }
        }
    }

    /** The view group a node's children go in. */
    private fun container(v: View): ViewGroup = if (v is NilkScroll) v.content else v as ViewGroup

    @JvmStatic
    fun insert(parent: View, child: View, index: Int) {
        val p = container(parent)
        // Android throws if a view that has a parent is added: a move is
        // remove + add.
        if (child.parent === p) p.removeView(child)
        p.addView(child, index)
    }

    @JvmStatic
    fun remove(parent: View, child: View) = container(parent).removeView(child)

    @JvmStatic
    fun setContentSize(view: View, widthDp: Float, heightDp: Float) =
        (view as NilkScroll).setContentSize(widthDp, heightDp)

    @JvmStatic
    fun scrollTo(view: View, offsetDp: Float, animated: Boolean) =
        (view as NilkScroll).scrollTo(offsetDp, animated)
}

/**
 * Taps, double taps, long presses and pans on a [NilkView] (a
 * `GestureDetector`). It takes every touch that starts in its bounds that
 * its children don't, like Flutter's `HitTestBehavior.opaque`. Once a pan
 * starts it keeps the touch from scrolling ancestors.
 */
class NilkGestures(private val view: View, var node: Long) {
    var mask = 0
        private set
    private val density = view.resources.displayMetrics.density
    private val slop = ViewConfiguration.get(view.context).scaledTouchSlop
    private var tracker: VelocityTracker? = null
    private var downX = 0f
    private var downY = 0f
    private var lastX = 0f
    private var lastY = 0f
    private var panning = false

    private val listener = object : GestureDetector.SimpleOnGestureListener() {
        override fun onDown(e: MotionEvent) = true
        override fun onSingleTapUp(e: MotionEvent): Boolean {
            // Without double taps there is nothing to wait for.
            if (!has(NilkEvents.DOUBLE_TAP)) tap(NilkEvents.TAP, e)
            return true
        }
        override fun onSingleTapConfirmed(e: MotionEvent): Boolean {
            if (has(NilkEvents.DOUBLE_TAP)) tap(NilkEvents.TAP, e)
            return true
        }
        override fun onDoubleTap(e: MotionEvent): Boolean {
            tap(NilkEvents.DOUBLE_TAP, e)
            return true
        }
        override fun onLongPress(e: MotionEvent) = tap(NilkEvents.LONG_PRESS, e)
    }
    private val detector = GestureDetector(view.context, listener)

    private fun has(kind: Int) = mask and (1 shl kind) != 0
    private val pans get() =
        has(NilkEvents.PAN_START) || has(NilkEvents.PAN_UPDATE) || has(NilkEvents.PAN_END)

    fun set(kind: Int, on: Boolean) {
        mask = if (on) mask or (1 shl kind) else mask and (1 shl kind).inv()
        detector.setIsLongpressEnabled(has(NilkEvents.LONG_PRESS))
        detector.setOnDoubleTapListener(if (has(NilkEvents.DOUBLE_TAP)) listener else null)
    }

    private fun tap(kind: Int, e: MotionEvent) {
        if (has(kind)) NilkEvents.send(node, kind, e.x / density, e.y / density)
    }

    private fun send(kind: Int, x: Float, y: Float, c: Float, d: Float) {
        if (has(kind)) {
            NilkEvents.send(node, kind, x / density, y / density, c / density, d / density)
        }
    }

    fun onTouch(e: MotionEvent): Boolean {
        if (!panning) detector.onTouchEvent(e)
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                downX = e.x; downY = e.y
                panning = false
                tracker?.recycle()
                tracker = VelocityTracker.obtain().also { it.addMovement(e) }
            }
            MotionEvent.ACTION_MOVE -> {
                tracker?.addMovement(e)
                if (pans && !panning && hypot(e.x - downX, e.y - downY) > slop) {
                    panning = true
                    view.parent?.requestDisallowInterceptTouchEvent(true)
                    // No tap or long press once dragging.
                    val cancel = MotionEvent.obtain(e)
                    cancel.action = MotionEvent.ACTION_CANCEL
                    detector.onTouchEvent(cancel)
                    cancel.recycle()
                    send(NilkEvents.PAN_START, downX, downY, 0f, 0f)
                    lastX = downX; lastY = downY
                }
                if (panning) {
                    send(NilkEvents.PAN_UPDATE, e.x, e.y, e.x - lastX, e.y - lastY)
                    lastX = e.x; lastY = e.y
                }
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                tracker?.addMovement(e)
                if (panning) {
                    val t = tracker!!
                    t.computeCurrentVelocity(1000)
                    send(NilkEvents.PAN_END, e.x, e.y, t.xVelocity, t.yVelocity)
                }
                panning = false
                tracker?.recycle()
                tracker = null
            }
        }
        return true
    }
}

/**
 * A `TextField`: an [EditText] whose text Rust sets (`value`) without the
 * change being reported back.
 */
class NilkField(ctx: Context) : EditText(ctx) {
    private var node = 0L
    private var changes = false
    private var submits = false
    /** Set while Rust changes the text, so it isn't reported. */
    private var muted = false
    private var keyboard = 0
    private var obscure = false
    private var lineCount = 1
    /** The theme's underline, until the app gives the field a background. */
    private var themeBackground = background
    private val themePadding = intArrayOf(paddingLeft, paddingTop, paddingRight, paddingBottom)
    // The text's style (`TextField::style`); null: the theme's.
    private var family: String? = null
    private var weight = 400
    private var italic = false
    private var sizeSp: Float? = null
    private var spacing: Float? = null
    private var appColor: Int? = null
    private var appHintColor: Int? = null
    private var collapsed = false

    init {
        setTextSize(TypedValue.COMPLEX_UNIT_SP, NilkView.DEFAULT_TEXT_SP)
        applyInputType()
        imeOptions = EditorInfo.IME_ACTION_DONE
        addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}
            override fun onTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}
            override fun afterTextChanged(s: Editable) {
                if (changes && !muted) {
                    NilkEvents.send(node, NilkEvents.TEXT_CHANGED, text = s.toString())
                }
            }
        })
        setOnEditorActionListener { _, _, _ ->
            if (submits) NilkEvents.send(node, NilkEvents.TEXT_SUBMITTED, text = text.toString())
            false // the default: Done hides the keyboard, Next moves focus
        }
    }

    /** After a switch to or from dark mode: the theme's new colours. */
    fun themeChanged() {
        if (appColor == null) {
            NilkNav.themeColors(context, android.R.attr.editTextColor)?.let { setTextColor(it) }
        }
        if (appHintColor == null) {
            NilkNav.themeColors(context, android.R.attr.textColorHint)?.let { setHintTextColor(it) }
        }
        if (background === themeBackground) {
            themeBackground = NilkNav.themeDrawable(context, android.R.attr.editTextBackground)
            background = themeBackground
        }
    }

    fun listen(node: Long, kind: Int, on: Boolean) {
        this.node = node
        when (kind) {
            NilkEvents.TEXT_CHANGED -> changes = on
            NilkEvents.TEXT_SUBMITTED -> submits = on
        }
    }

    fun setValue(v: String) {
        if (text.toString() == v) return
        val end = selectionEnd
        muted = true
        setText(v)
        setSelection(min(max(end, 0), v.length))
        muted = false
    }

    /**
     * A style prop: the text's font and color, the hint's color, and
     * `collapsed` (no underline or padding). Floats arrive as their bits.
     */
    fun setStyle(name: String, unset: Boolean, s: String?, i: Long, b: Boolean) {
        val float = if (unset) null else Double.fromBits(i).toFloat()
        when (name) {
            "font_family" -> { family = if (unset) null else s; applyFont() }
            "font_weight" -> { weight = if (unset) 400 else i.toInt(); applyFont() }
            "italic" -> { italic = !unset && b; applyFont() }
            "font_size" -> { sizeSp = float; applyFont() }
            "letter_spacing" -> { spacing = float; applyFont() }
            "color" -> {
                appColor = if (unset) null else i.toInt()
                val c = appColor
                if (c != null) setTextColor(c) else themeChanged()
            }
            "hint_color" -> {
                appHintColor = if (unset) null else i.toInt()
                val c = appHintColor
                if (c != null) setHintTextColor(c) else themeChanged()
            }
            "collapsed" -> setCollapsed(!unset && b)
        }
    }

    private fun applyFont() {
        val size = sizeSp ?: NilkView.DEFAULT_TEXT_SP
        setTextSize(TypedValue.COMPLEX_UNIT_SP, size)
        letterSpacing = (spacing ?: 0f) / size
        typeface = NilkView.font(context, family, weight, italic)
    }

    private fun setCollapsed(on: Boolean) {
        if (on == collapsed) return
        collapsed = on
        if (on) {
            background = null
            setPadding(0, 0, 0, 0)
        } else {
            themeBackground = NilkNav.themeDrawable(context, android.R.attr.editTextBackground)
            background = themeBackground
            setPadding(themePadding[0], themePadding[1], themePadding[2], themePadding[3])
        }
    }

    fun setObscure(on: Boolean) { obscure = on; applyInputType() }
    fun setKeyboard(k: Int) { keyboard = k; applyInputType() }

    fun setLineCount(n: Int) {
        lineCount = max(1, n)
        applyInputType()
        if (lineCount > 1) {
            minLines = lineCount
            maxLines = lineCount
        }
    }

    fun setAction(a: Int) {
        imeOptions = when (a) {
            1 -> EditorInfo.IME_ACTION_GO
            2 -> EditorInfo.IME_ACTION_NEXT
            3 -> EditorInfo.IME_ACTION_SEARCH
            4 -> EditorInfo.IME_ACTION_SEND
            5 -> EditorInfo.IME_ACTION_NONE
            else -> EditorInfo.IME_ACTION_DONE
        }
    }

    private fun applyInputType() {
        val text = InputType.TYPE_CLASS_TEXT
        var t = when (keyboard) {
            2 -> InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_DECIMAL
            3 -> InputType.TYPE_CLASS_PHONE
            4 -> text or InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS
            5 -> text or InputType.TYPE_TEXT_VARIATION_URI
            6 -> text or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
            else -> text
        }
        if (obscure) {
            t = if (keyboard == 2) {
                InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_VARIATION_PASSWORD
            } else {
                text or InputType.TYPE_TEXT_VARIATION_PASSWORD
            }
        }
        if (lineCount > 1 || keyboard == 1) t = t or InputType.TYPE_TEXT_FLAG_MULTI_LINE
        if (t == inputType) return
        muted = true
        val (start, end) = selectionStart to selectionEnd
        // Sets single-line mode and the password transformation from the
        // type (and moves the cursor to the start).
        inputType = t
        // Password types switch to a monospace font: back to the field's.
        typeface = NilkView.font(context, family, weight, italic)
        if (start >= 0) setSelection(min(start, length()), min(end, length()))
        muted = false
    }
}

/**
 * A scroll view (`SingleChildScrollView`, `ListView`) around [content],
 * where Rust puts the children (at frames in content coordinates) and sets
 * the size. It scrolls itself, as `android.widget.ScrollView` and
 * `HorizontalScrollView` do, and is ported from them (#173): touches are
 * taken from children once they move past the touch slop along the axis,
 * flings run on an [OverScroller], and the edges stretch (Android 12+) or
 * glow ([EdgeEffect]). Built with the theme's `scrollViewStyle`, for its
 * scroll bars.
 */
class NilkScroll(ctx: Context) : ViewGroup(ctx, null, android.R.attr.scrollViewStyle) {
    val content = NilkView(ctx)
    var node = 0L
    var listening = false
    private var vertical = true
    private val density = resources.displayMetrics.density
    private var reported = floatArrayOf(Float.NaN, Float.NaN)

    private val scroller = android.widget.OverScroller(ctx)
    private val edgeStart = android.widget.EdgeEffect(ctx)
    private val edgeEnd = android.widget.EdgeEffect(ctx)
    private val touchSlop: Int
    private val minVelocity: Int
    private val maxVelocity: Int
    private val wheelFactor: Float
    private var velocity: VelocityTracker? = null
    private var dragging = false
    private var lastMotion = 0
    private var activePointer = INVALID_POINTER
    /** When [smoothScrollBy] last ran, for its 250 ms rule. */
    private var lastScroll = 0L
    private var layoutDirty = true
    private var childToScrollTo: View? = null
    private val rect = android.graphics.Rect()

    init {
        val c = ViewConfiguration.get(ctx)
        touchSlop = c.scaledTouchSlop
        minVelocity = c.scaledMinimumFlingVelocity
        maxVelocity = c.scaledMaximumFlingVelocity
        wheelFactor = if (Build.VERSION.SDK_INT >= 26) {
            c.scaledVerticalScrollFactor
        } else {
            64 * density
        }
        isFocusable = true
        descendantFocusability = FOCUS_AFTER_DESCENDANTS
        setWillNotDraw(false)
        addView(content)
    }

    private companion object {
        const val INVALID_POINTER = -1
        /** `ScrollView.ANIMATED_SCROLL_GAP`. */
        const val ANIMATED_SCROLL_GAP = 250L
    }

    fun setVertical(v: Boolean) {
        if (v == vertical) return
        vertical = v
        scroller.abortAnimation()
        super.scrollTo(0, 0)
        isVerticalScrollBarEnabled = v
        isHorizontalScrollBarEnabled = !v
        requestLayout()
    }

    fun setContentSize(widthDp: Float, heightDp: Float) {
        content.contentWidth = (widthDp * density).roundToInt()
        content.contentHeight = (heightDp * density).roundToInt()
        content.requestLayout()
        // The largest offset changed: report it once laid out.
        post { report() }
    }

    fun scrollTo(offsetDp: Float, animated: Boolean) {
        // After the pending layout pass, so the new content size applies.
        post {
            val px = (offsetDp * density).roundToInt()
            if (vertical) {
                if (animated) smoothScrollBy(0, px - scrollY) else scrollTo(scrollX, px)
            } else {
                if (animated) smoothScrollBy(px - scrollX, 0) else scrollTo(px, scrollY)
            }
            report()
        }
    }

    // --- Size and layout --------------------------------------------------

    /** The viewport's length along the axis. */
    private fun viewport(): Int =
        if (vertical) height - paddingTop - paddingBottom else width - paddingLeft - paddingRight

    /** The content's length along the axis. */
    private fun contentLength(): Int = if (vertical) content.height else content.width

    /** The largest offset. */
    private fun scrollRange(): Int = max(0, contentLength() - viewport())

    private fun offset(): Int = if (vertical) scrollY else scrollX

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val w = MeasureSpec.getSize(widthMeasureSpec)
        val h = MeasureSpec.getSize(heightMeasureSpec)
        setMeasuredDimension(w, h)
        val innerW = max(0, w - paddingLeft - paddingRight)
        val innerH = max(0, h - paddingTop - paddingBottom)
        // As a ScrollView measures its child (Android 6+): unbounded along
        // the axis, with the viewport's size as the hint.
        content.measure(
            MeasureSpec.makeMeasureSpec(innerW, if (vertical) MeasureSpec.EXACTLY else MeasureSpec.UNSPECIFIED),
            MeasureSpec.makeMeasureSpec(innerH, if (vertical) MeasureSpec.UNSPECIFIED else MeasureSpec.EXACTLY))
    }

    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        content.layout(
            paddingLeft, paddingTop,
            paddingLeft + content.measuredWidth, paddingTop + content.measuredHeight)
        layoutDirty = false
        childToScrollTo?.let { if (isDescendant(it)) scrollToChild(it) }
        childToScrollTo = null
        // The content may have shrunk below the offset.
        scrollTo(scrollX, scrollY)
        dropStaleEdges()
    }

    /**
     * Drops the stretch (or glow) of an edge the view isn't at. An edge is
     * pulled only at its end, but the content can grow while it's
     * stretched (a list's next page arriving as you reach its end), and
     * an edge drawn off screen never relaxes: it would then take every
     * drag and fling toward it, and the view would stay stuck where the
     * end used to be.
     */
    private fun dropStaleEdges() {
        if (!edgeEnd.isFinished && offset() < scrollRange()) {
            edgeEnd.finish()
            invalidate()
        }
        if (!edgeStart.isFinished && offset() > 0) {
            edgeStart.finish()
            invalidate()
        }
    }

    override fun requestLayout() {
        layoutDirty = true
        super.requestLayout()
    }

    override fun scrollTo(x: Int, y: Int) {
        // Clamped to the content, as a ScrollView.
        val nx = if (vertical) 0 else x.coerceIn(0, scrollRange())
        val ny = if (vertical) y.coerceIn(0, scrollRange()) else 0
        if (nx != scrollX || ny != scrollY) super.scrollTo(nx, ny)
    }

    override fun onScrollChanged(l: Int, t: Int, oldl: Int, oldt: Int) {
        super.onScrollChanged(l, t, oldl, oldt)
        report()
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        // Drawn within its bounds: its parent (a NilkView) doesn't clip its
        // children, and a ViewGroup clips its scrolled children only when it
        // has padding. (The ScrollView was clipped by its FrameLayout.)
        clipBounds = android.graphics.Rect(0, 0, w, h)
        post { report() }
        // The keyboard shrank it: keep a focused child that was visible so.
        val focused = findFocus()
        if (focused == null || focused === this) return
        if (isWithinDeltaOfScreen(focused, 0, if (vertical) oldh else oldw)) {
            focused.getDrawingRect(rect)
            offsetDescendantRectToMyCoords(focused, rect)
            scrollBy(rect)
        }
    }

    private fun report() {
        if (!listening) return
        val offset = offset() / density
        val extent = if (vertical) content.contentHeight - height else content.contentWidth - width
        val maxOffset = max(0, extent) / density
        if (offset == reported[0] && maxOffset == reported[1]) return
        reported = floatArrayOf(offset, maxOffset)
        NilkEvents.send(node, NilkEvents.SCROLL, offset, maxOffset)
    }

    // --- Touches -----------------------------------------------------------

    private fun motion(e: MotionEvent, index: Int): Int =
        (if (vertical) e.getY(index) else e.getX(index)).toInt()

    /** Where along the edge a touch is, 0..1, as `EdgeEffect` wants it. */
    private fun across(e: MotionEvent, index: Int): Float =
        if (vertical) e.getX(index) / width else e.getY(index) / height

    private fun canOverscroll(): Boolean = when (overScrollMode) {
        OVER_SCROLL_ALWAYS -> true
        OVER_SCROLL_IF_CONTENT_SCROLLS -> scrollRange() > 0
        else -> false
    }

    private fun inChild(x: Int, y: Int): Boolean {
        val sx = scrollX
        val sy = scrollY
        return y >= content.top - sy && y < content.bottom - sy &&
            x >= content.left - sx && x < content.right - sx
    }

    override fun onInterceptTouchEvent(e: MotionEvent): Boolean {
        val action = e.actionMasked
        if (action == MotionEvent.ACTION_MOVE && dragging) return true
        if (offset() == 0 && !canScroll(1)) return false
        when (action) {
            MotionEvent.ACTION_MOVE -> {
                if (activePointer != INVALID_POINTER) {
                    val index = e.findPointerIndex(activePointer)
                    if (index >= 0) {
                        val m = motion(e, index)
                        if (kotlin.math.abs(m - lastMotion) > touchSlop) {
                            dragging = true
                            lastMotion = m
                            tracker().addMovement(e)
                            parent?.requestDisallowInterceptTouchEvent(true)
                        }
                    }
                }
            }
            MotionEvent.ACTION_DOWN -> {
                if (!inChild(e.x.toInt(), e.y.toInt())) {
                    dragging = false
                    recycleTracker()
                } else {
                    lastMotion = motion(e, 0)
                    activePointer = e.getPointerId(0)
                    velocity?.clear()
                    tracker().addMovement(e)
                    // Touching a fling (or an edge still moving) catches it.
                    scroller.computeScrollOffset()
                    dragging = !scroller.isFinished || !edgeStart.isFinished || !edgeEnd.isFinished
                    if (stretched(edgeStart) || stretched(edgeEnd)) {
                        scroller.abortAnimation()
                    }
                }
            }
            MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_UP -> {
                dragging = false
                activePointer = INVALID_POINTER
                recycleTracker()
                if (springBack()) postInvalidateOnAnimation()
            }
            MotionEvent.ACTION_POINTER_UP -> secondaryPointerUp(e)
        }
        return dragging
    }

    @android.annotation.SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(e: MotionEvent): Boolean {
        tracker()
        val moved = MotionEvent.obtain(e)
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                if (childCount == 0) {
                    moved.recycle()
                    return false
                }
                dragging = !scroller.isFinished
                if (dragging) parent?.requestDisallowInterceptTouchEvent(true)
                if (!scroller.isFinished) scroller.abortAnimation()
                lastMotion = motion(e, 0)
                activePointer = e.getPointerId(0)
            }
            MotionEvent.ACTION_MOVE -> {
                val index = e.findPointerIndex(activePointer)
                if (index >= 0) drag(e, index)
            }
            MotionEvent.ACTION_UP -> {
                if (dragging) {
                    val t = tracker()
                    t.computeCurrentVelocity(1000, maxVelocity.toFloat())
                    val v = (if (vertical) t.getYVelocity(activePointer) else t.getXVelocity(activePointer)).toInt()
                    if (kotlin.math.abs(v) > minVelocity) {
                        flingOrAbsorb(-v)
                    } else if (springBack()) {
                        postInvalidateOnAnimation()
                    }
                    activePointer = INVALID_POINTER
                    endDrag()
                }
            }
            MotionEvent.ACTION_CANCEL -> {
                if (dragging && childCount > 0) {
                    if (springBack()) postInvalidateOnAnimation()
                    activePointer = INVALID_POINTER
                    endDrag()
                }
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                val index = e.actionIndex
                lastMotion = motion(e, index)
                activePointer = e.getPointerId(index)
            }
            MotionEvent.ACTION_POINTER_UP -> {
                secondaryPointerUp(e)
                val index = e.findPointerIndex(activePointer)
                if (index >= 0) lastMotion = motion(e, index)
            }
        }
        velocity?.addMovement(moved)
        moved.recycle()
        return true
    }

    /** A move while touched: past the slop, scrolls; past an end, pulls its edge. */
    private fun drag(e: MotionEvent, index: Int) {
        dropStaleEdges()
        val m = motion(e, index)
        var delta = lastMotion - m
        delta -= releaseEdge(delta, across(e, index))
        if (!dragging && kotlin.math.abs(delta) > touchSlop) {
            parent?.requestDisallowInterceptTouchEvent(true)
            dragging = true
            delta += if (delta > 0) -touchSlop else touchSlop
        }
        if (!dragging) return
        lastMotion = m
        val old = offset()
        val range = scrollRange()
        if (vertical) scrollTo(scrollX, old + delta) else scrollTo(old + delta, scrollY)
        if (canOverscroll()) {
            val pulledTo = old + delta
            val length = (if (vertical) height else width).toFloat()
            if (pulledTo < 0) {
                pull(edgeStart, -delta / length, 1f - across(e, index))
                if (!edgeEnd.isFinished) edgeEnd.onRelease()
            } else if (pulledTo > range) {
                pull(edgeEnd, delta / length, across(e, index))
                if (!edgeStart.isFinished) edgeStart.onRelease()
            }
            if (!edgeStart.isFinished || !edgeEnd.isFinished) postInvalidateOnAnimation()
        }
    }

    private fun pull(edge: android.widget.EdgeEffect, distance: Float, across: Float) {
        if (Build.VERSION.SDK_INT >= 31) edge.onPullDistance(distance, across) else edge.onPull(distance, across)
    }

    private fun stretched(edge: android.widget.EdgeEffect): Boolean =
        Build.VERSION.SDK_INT >= 31 && edge.distance != 0f

    /**
     * Moving back from a stretched edge first undoes the stretch (Android
     * 12+): the pixels of [delta] that did so.
     */
    private fun releaseEdge(delta: Int, across: Float): Int {
        if (Build.VERSION.SDK_INT < 31) return 0
        val length = (if (vertical) height else width).toFloat()
        val pull = delta / length
        var consumed = 0f
        if (edgeStart.distance != 0f) {
            consumed = -edgeStart.onPullDistance(-pull, 1f - across)
            if (edgeStart.distance == 0f) edgeStart.onRelease()
        } else if (edgeEnd.distance != 0f) {
            consumed = edgeEnd.onPullDistance(pull, across)
            if (edgeEnd.distance == 0f) edgeEnd.onRelease()
        }
        val px = (consumed * length).roundToInt()
        if (px != 0) invalidate()
        return px
    }

    /** A fling: into a stretched edge it is absorbed there (Android 12+). */
    private fun flingOrAbsorb(v: Int) {
        dropStaleEdges()
        if (stretched(edgeStart) && v < 0) {
            edgeStart.onAbsorb(-v)
        } else if (stretched(edgeEnd) && v > 0) {
            edgeEnd.onAbsorb(v)
        } else {
            fling(v)
        }
    }

    private fun fling(v: Int) {
        if (childCount == 0) return
        val view = viewport()
        val range = max(0, contentLength() - view)
        if (vertical) {
            scroller.fling(scrollX, scrollY, 0, v, 0, 0, 0, range, 0, view / 2)
        } else {
            scroller.fling(scrollX, scrollY, v, 0, 0, range, 0, 0, view / 2, 0)
        }
        postInvalidateOnAnimation()
    }

    private fun springBack(): Boolean =
        if (vertical) scroller.springBack(scrollX, scrollY, 0, 0, 0, scrollRange())
        else scroller.springBack(scrollX, scrollY, 0, scrollRange(), 0, 0)

    private fun endDrag() {
        dragging = false
        recycleTracker()
        edgeStart.onRelease()
        edgeEnd.onRelease()
    }

    private fun secondaryPointerUp(e: MotionEvent) {
        val index = e.actionIndex
        if (e.getPointerId(index) == activePointer) {
            val other = if (index == 0) 1 else 0
            lastMotion = motion(e, other)
            activePointer = e.getPointerId(other)
            velocity?.clear()
        }
    }

    private fun tracker(): VelocityTracker = velocity ?: VelocityTracker.obtain().also { velocity = it }

    private fun recycleTracker() {
        velocity?.recycle()
        velocity = null
    }

    override fun requestDisallowInterceptTouchEvent(disallow: Boolean) {
        if (disallow) recycleTracker()
        super.requestDisallowInterceptTouchEvent(disallow)
    }

    override fun computeScroll() {
        if (!scroller.computeScrollOffset()) return
        val old = offset()
        val now = if (vertical) scroller.currY else scroller.currX
        if (now != old) {
            val range = scrollRange()
            // Past an end the fling stops there and the edge takes it.
            if (vertical) super.scrollTo(scrollX, now.coerceIn(0, range))
            else super.scrollTo(now.coerceIn(0, range), scrollY)
            if (canOverscroll()) {
                val v = scroller.currVelocity.toInt()
                if (now < 0 && old >= 0) {
                    edgeStart.onAbsorb(v)
                    scroller.abortAnimation()
                } else if (now > range && old <= range) {
                    edgeEnd.onAbsorb(v)
                    scroller.abortAnimation()
                }
            }
        }
        if (!awakenScrollBars()) postInvalidateOnAnimation()
    }

    /** Scrolls by ([dx], [dy]), animated, as `ScrollView.smoothScrollBy`. */
    private fun smoothScrollBy(dx: Int, dy: Int) {
        if (childCount == 0) return
        val now = android.view.animation.AnimationUtils.currentAnimationTimeMillis()
        if (now - lastScroll > ANIMATED_SCROLL_GAP) {
            val range = scrollRange()
            if (vertical) {
                val d = (scrollY + dy).coerceIn(0, range) - scrollY
                scroller.startScroll(scrollX, scrollY, 0, d)
            } else {
                val d = (scrollX + dx).coerceIn(0, range) - scrollX
                scroller.startScroll(scrollX, scrollY, d, 0)
            }
            postInvalidateOnAnimation()
        } else {
            if (!scroller.isFinished) scroller.abortAnimation()
            scrollBy(dx, dy)
        }
        lastScroll = android.view.animation.AnimationUtils.currentAnimationTimeMillis()
    }

    private fun canScroll(direction: Int): Boolean =
        if (vertical) canScrollVertically(direction) else canScrollHorizontally(direction)

    override fun onGenericMotionEvent(e: MotionEvent): Boolean {
        if (e.actionMasked == MotionEvent.ACTION_SCROLL &&
            e.isFromSource(android.view.InputDevice.SOURCE_CLASS_POINTER)
        ) {
            val axis = if (vertical) {
                e.getAxisValue(MotionEvent.AXIS_VSCROLL)
            } else {
                val h = e.getAxisValue(MotionEvent.AXIS_HSCROLL)
                if (h != 0f) -h else e.getAxisValue(MotionEvent.AXIS_VSCROLL)
            }
            val delta = (axis * wheelFactor).roundToInt()
            if (delta != 0) {
                val old = offset()
                val to = (old - delta).coerceIn(0, scrollRange())
                if (to != old) {
                    if (vertical) super.scrollTo(scrollX, to) else super.scrollTo(to, scrollY)
                    return true
                }
            }
        }
        return super.onGenericMotionEvent(e)
    }

    // --- Edges and scroll bars --------------------------------------------

    override fun draw(canvas: android.graphics.Canvas) {
        super.draw(canvas)
        val w = width
        val h = height
        if (!edgeStart.isFinished) {
            val saved = canvas.save()
            if (vertical) {
                canvas.translate(0f, min(0, scrollY).toFloat())
                edgeStart.setSize(w, h)
            } else {
                val inner = h - paddingTop - paddingBottom
                canvas.rotate(270f)
                canvas.translate((-inner + paddingTop).toFloat(), min(0, scrollX).toFloat())
                edgeStart.setSize(inner, w)
            }
            if (edgeStart.draw(canvas)) postInvalidateOnAnimation()
            canvas.restoreToCount(saved)
        }
        if (!edgeEnd.isFinished) {
            val saved = canvas.save()
            if (vertical) {
                canvas.translate(-w.toFloat(), (max(scrollRange(), scrollY) + h).toFloat())
                canvas.rotate(180f, w.toFloat(), 0f)
                edgeEnd.setSize(w, h)
            } else {
                val inner = h - paddingTop - paddingBottom
                canvas.rotate(90f)
                canvas.translate(-paddingTop.toFloat(), -(max(scrollRange(), scrollX) + w).toFloat())
                edgeEnd.setSize(inner, w)
            }
            if (edgeEnd.draw(canvas)) postInvalidateOnAnimation()
            canvas.restoreToCount(saved)
        }
    }

    override fun computeVerticalScrollRange(): Int = if (vertical) barRange() else super.computeVerticalScrollRange()
    override fun computeHorizontalScrollRange(): Int = if (vertical) super.computeHorizontalScrollRange() else barRange()
    override fun computeVerticalScrollOffset(): Int = max(0, super.computeVerticalScrollOffset())
    override fun computeHorizontalScrollOffset(): Int = max(0, super.computeHorizontalScrollOffset())

    /** The scroll bar's range, longer while past an end, as a ScrollView's. */
    private fun barRange(): Int {
        val view = viewport()
        var range = if (vertical) content.bottom else content.right
        val offset = offset()
        val over = max(0, range - view)
        if (offset < 0) range -= offset else if (offset > over) range += offset - over
        return range
    }

    // --- Focus -------------------------------------------------------------

    override fun requestChildFocus(child: View?, focused: View?) {
        if (focused != null && (Build.VERSION.SDK_INT < 28 || focused.revealOnFocusHint)) {
            if (!layoutDirty) scrollToChild(focused) else childToScrollTo = focused
        }
        super.requestChildFocus(child, focused)
    }

    override fun requestChildRectangleOnScreen(
        child: View, rectangle: android.graphics.Rect, immediate: Boolean,
    ): Boolean {
        rectangle.offset(child.left - child.scrollX, child.top - child.scrollY)
        val delta = deltaToShow(rectangle)
        if (delta == 0) return false
        if (immediate) {
            if (vertical) scrollBy(0, delta) else scrollBy(delta, 0)
        } else {
            if (vertical) smoothScrollBy(0, delta) else smoothScrollBy(delta, 0)
        }
        return true
    }

    private fun scrollToChild(child: View) {
        child.getDrawingRect(rect)
        offsetDescendantRectToMyCoords(child, rect)
        scrollBy(rect)
    }

    private fun scrollBy(r: android.graphics.Rect) {
        val delta = deltaToShow(r)
        if (delta != 0) if (vertical) scrollBy(0, delta) else scrollBy(delta, 0)
    }

    private fun isDescendant(v: View): Boolean {
        if (v === this) return true
        val p = v.parent
        return p is View && isDescendant(p)
    }

    private fun isWithinDeltaOfScreen(v: View, delta: Int, length: Int): Boolean {
        v.getDrawingRect(rect)
        offsetDescendantRectToMyCoords(v, rect)
        val start = if (vertical) rect.top else rect.left
        val end = if (vertical) rect.bottom else rect.right
        return end + delta >= offset() && start - delta <= offset() + length
    }

    /**
     * How far to scroll to show [r] (in content coordinates), as
     * `ScrollView.computeScrollDeltaToGetChildRectOnScreen`.
     */
    private fun deltaToShow(r: android.graphics.Rect): Int {
        if (childCount == 0) return 0
        val length = if (vertical) height else width
        val screenStart = offset()
        val screenEnd = screenStart + length
        val start = if (vertical) r.top else r.left
        val end = if (vertical) r.bottom else r.right
        val size = end - start
        var delta = 0
        if (end > screenEnd && start > screenStart) {
            delta += if (size > length) start - screenStart else end - screenEnd
            val contentEnd = if (vertical) content.bottom else content.right
            delta = min(delta, contentEnd - screenEnd)
        } else if (start < screenStart && end < screenEnd) {
            delta -= if (size > length) screenEnd - end else screenStart - start
            delta = max(delta, -offset())
        }
        return delta
    }

    // --- Accessibility -----------------------------------------------------

    override fun getAccessibilityClassName(): CharSequence =
        if (vertical) "android.widget.ScrollView" else "android.widget.HorizontalScrollView"

    override fun onInitializeAccessibilityNodeInfo(info: android.view.accessibility.AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(info)
        val range = scrollRange()
        if (isEnabled && range > 0) {
            info.isScrollable = true
            if (offset() > 0) {
                info.addAction(android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_BACKWARD)
            }
            if (offset() < range) {
                info.addAction(android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_FORWARD)
            }
        }
    }

    override fun onInitializeAccessibilityEvent(event: android.view.accessibility.AccessibilityEvent) {
        super.onInitializeAccessibilityEvent(event)
        val range = scrollRange()
        event.isScrollable = range > 0
        event.scrollX = scrollX
        event.scrollY = scrollY
        event.maxScrollX = if (vertical) scrollX else range
        event.maxScrollY = if (vertical) range else scrollY
    }

    override fun performAccessibilityAction(action: Int, arguments: android.os.Bundle?): Boolean {
        if (super.performAccessibilityAction(action, arguments)) return true
        if (!isEnabled) return false
        val page = viewport()
        val to = when (action) {
            android.view.accessibility.AccessibilityNodeInfo.ACTION_SCROLL_FORWARD ->
                min(offset() + page, scrollRange())
            android.view.accessibility.AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD ->
                max(offset() - page, 0)
            else -> return false
        }
        if (to == offset()) return false
        if (vertical) smoothScrollBy(0, to - offset()) else smoothScrollBy(to - offset(), 0)
        return true
    }
}

/**
 * An `Image`: loaded by [NilkImages], drawn with Flutter's `BoxFit` (one
 * image pixel is one logical pixel at natural size), clipped to its bounds.
 * A View that draws the bitmap itself, not an `android.widget.ImageView`
 * (#173). Rust sizes it from the size [NilkEvents.IMAGE_LOADED] reports.
 */
class NilkImage(ctx: Context) : View(ctx) {
    companion object {
        // BoxFit codes.
        const val FILL = 0
        const val CONTAIN = 1
        const val COVER = 2
        const val FIT_WIDTH = 3
        const val FIT_HEIGHT = 4
        const val NONE = 5
        const val SCALE_DOWN = 6
    }

    var node = 0L
    var listening = false
    private var src: String? = null
    private var fit = SCALE_DOWN
    /** Bumped per source, so a load for an older one is dropped. */
    private var generation = 0
    /** The image's size in image pixels (it may be decoded smaller). */
    private var naturalW = 0
    private var naturalH = 0
    private var bitmap: Bitmap? = null
    /** Bitmap pixels to view pixels, for [fit]. */
    private val matrix = Matrix()
    /** Filtered when scaled, as a `BitmapDrawable` draws. */
    private val paint = android.graphics.Paint(
        android.graphics.Paint.FILTER_BITMAP_FLAG or android.graphics.Paint.DITHER_FLAG)

    fun setSrc(s: String?) {
        if (s == src) return
        src = s
        val gen = ++generation
        setBitmap(null)
        naturalW = 0
        naturalH = 0
        if (s == null) return
        // After this flush's frames are set: they size the decode.
        post {
            if (gen != generation) return@post
            val f = layoutParams as? NilkView.Frame
            NilkImages.load(context, s, f?.width ?: 0, f?.height ?: 0) { image, error ->
                if (gen != generation) return@load
                if (image != null) {
                    naturalW = image.width
                    naturalH = image.height
                    setBitmap(image.bitmap)
                    if (listening) {
                        NilkEvents.send(
                            node, NilkEvents.IMAGE_LOADED,
                            image.width.toFloat(), image.height.toFloat())
                    }
                } else if (listening) {
                    NilkEvents.send(node, NilkEvents.IMAGE_FAILED, text = error)
                }
            }
        }
    }

    private fun setBitmap(b: Bitmap?) {
        bitmap = b
        updateMatrix()
        invalidate()
    }

    fun setFit(f: Int) {
        fit = f
        updateMatrix()
        invalidate()
    }

    /** `tint`: Flutter's `color` with `BlendMode.srcIn` (null: none). */
    fun setTint(color: Int?) {
        paint.colorFilter = color?.let {
            android.graphics.PorterDuffColorFilter(it, android.graphics.PorterDuff.Mode.SRC_IN)
        }
        invalidate()
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        updateMatrix()
    }

    private fun updateMatrix() {
        val b = bitmap ?: return
        val dw = b.width.toFloat()
        val dh = b.height.toFloat()
        val vw = (width - paddingLeft - paddingRight).toFloat()
        val vh = (height - paddingTop - paddingBottom).toFloat()
        if (dw <= 0f || dh <= 0f || vw <= 0f || vh <= 0f) return
        // Natural size on screen: one image pixel per dp.
        val density = resources.displayMetrics.density
        val nw = naturalW * density
        val nh = naturalH * density
        val contain = min(vw / nw, vh / nh)
        val (tw, th) = when (fit) {
            FILL -> vw to vh
            CONTAIN -> nw * contain to nh * contain
            COVER -> max(vw / nw, vh / nh).let { nw * it to nh * it }
            FIT_WIDTH -> (vw / nw).let { nw * it to nh * it }
            FIT_HEIGHT -> (vh / nh).let { nw * it to nh * it }
            NONE -> nw to nh
            else -> min(1f, contain).let { nw * it to nh * it }
        }
        matrix.setScale(tw / dw, th / dh)
        matrix.postTranslate(paddingLeft + (vw - tw) / 2, paddingTop + (vh - th) / 2)
    }

    override fun onDraw(canvas: android.graphics.Canvas) {
        val b = bitmap ?: return
        canvas.save()
        canvas.clipRect(paddingLeft, paddingTop, width - paddingRight, height - paddingBottom)
        canvas.drawBitmap(b, matrix, paint)
        canvas.restore()
    }

    override fun getAccessibilityClassName(): CharSequence = "android.widget.ImageView"
}

/**
 * Loads images off the main thread: assets (`asset:<path>`) and `http(s)`
 * URLs, through a memory cache (decoded bitmaps, an eighth of the heap) and
 * a disk cache (downloaded bytes, `cacheDir/nilk-images`, trimmed to 64 MB).
 * Bitmaps are decoded no larger than needed for the view (or the screen):
 * from API 28 at exactly the size that covers it, and in graphics memory
 * only (hardware bitmaps: no second copy in the app's heap); before, at the
 * largest power-of-two reduction that still covers it.
 */
object NilkImages {
    class Loaded(val bitmap: Bitmap, val width: Int, val height: Int)

    private val pool = Executors.newFixedThreadPool(4)
    private val main = Handler(Looper.getMainLooper())
    private val memory = object : LruCache<String, Loaded>(
        (Runtime.getRuntime().maxMemory() / 8).toInt()) {
        override fun sizeOf(key: String, value: Loaded) = value.bitmap.allocationByteCount
    }
    /** Image sizes already known, so a memory hit needs no decoding. */
    private val sizes = HashMap<String, Pair<Int, Int>>()
    /** Loads in flight, by key, with their callbacks. */
    private val pending = HashMap<String, MutableList<(Loaded?, String?) -> Unit>>()

    private const val DISK_LIMIT = 64L shl 20

    private fun sample(w: Int, h: Int, tw: Int, th: Int): Int {
        var s = 1
        while (w / (s * 2) >= tw && h / (s * 2) >= th) s *= 2
        return s
    }

    /** The smallest size, in the image's proportions, covering [tw] x [th]. */
    private fun cover(w: Int, h: Int, tw: Int, th: Int): Pair<Int, Int> {
        val scale = min(1f, max(tw.toFloat() / w, th.toFloat() / h))
        return ceil(w * scale).toInt().coerceAtLeast(1) to ceil(h * scale).toInt().coerceAtLeast(1)
    }

    /** The memory cache key of [src] decoded for [tw] x [th]. */
    private fun cacheKey(src: String, w: Int, h: Int, tw: Int, th: Int): String =
        if (Build.VERSION.SDK_INT >= 28) {
            cover(w, h, tw, th).let { (dw, dh) -> "$src#${dw}x$dh" }
        } else {
            "$src#${sample(w, h, tw, th)}"
        }

    /**
     * Loads [src] for a view [targetW] x [targetH] pixels (0: unknown) and
     * calls [done] on the main thread with the image or an error.
     */
    fun load(
        context: Context, src: String, targetW: Int, targetH: Int,
        done: (Loaded?, String?) -> Unit,
    ) {
        val screen = context.resources.displayMetrics
        val tw = if (targetW > 0) targetW else screen.widthPixels
        val th = if (targetH > 0) targetH else screen.heightPixels
        sizes[src]?.let { (w, h) ->
            memory.get(cacheKey(src, w, h, tw, th))?.let {
                done(it, null)
                return
            }
        }
        val key = "$src@$tw x $th"
        pending[key]?.let {
            it.add(done)
            return
        }
        pending[key] = mutableListOf(done)
        val app = context.applicationContext
        pool.execute {
            val result = try {
                val bytes = bytes(app, src)
                val image = if (Build.VERSION.SDK_INT >= 28) {
                    decodeExact(bytes, tw, th)
                } else {
                    decodeSampled(bytes, tw, th)
                }
                Pair(image, null)
            } catch (e: Throwable) {
                Pair(null, e.message ?: e.javaClass.simpleName)
            }
            main.post {
                val (image, error) = result
                if (image != null) {
                    sizes[src] = image.width to image.height
                    memory.put(cacheKey(src, image.width, image.height, tw, th), image)
                }
                for (cb in pending.remove(key).orEmpty()) cb(image, error)
            }
        }
    }

    /**
     * [bytes] decoded at the size covering [tw] x [th], in graphics memory
     * where the decoder can (the default allocator: small images, and some
     * formats, stay in the heap).
     */
    @android.annotation.TargetApi(28)
    private fun decodeExact(bytes: ByteArray, tw: Int, th: Int): Loaded {
        var w = 0
        var h = 0
        val source = android.graphics.ImageDecoder.createSource(java.nio.ByteBuffer.wrap(bytes))
        val bitmap = android.graphics.ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
            w = info.size.width
            h = info.size.height
            val (dw, dh) = cover(w, h, tw, th)
            if (dw < w || dh < h) decoder.setTargetSize(dw, dh)
        }
        return Loaded(bitmap, w, h)
    }

    /** [bytes] decoded at the largest power-of-two reduction covering [tw] x [th]. */
    private fun decodeSampled(bytes: ByteArray, tw: Int, th: Int): Loaded {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        if (bounds.outWidth <= 0) throw Exception("not an image")
        val s = sample(bounds.outWidth, bounds.outHeight, tw, th)
        val opts = BitmapFactory.Options().apply { inSampleSize = s }
        val bitmap = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts)
            ?: throw Exception("could not decode")
        return Loaded(bitmap, bounds.outWidth, bounds.outHeight)
    }

    /** The encoded image: from the assets, the disk cache or the network. */
    private fun bytes(context: Context, src: String): ByteArray {
        if (src.startsWith("asset:")) {
            return context.assets.open(src.removePrefix("asset:")).use { it.readBytes() }
        }
        val dir = File(context.cacheDir, "nilk-images")
        dir.mkdirs()
        val name = MessageDigest.getInstance("SHA-1").digest(src.toByteArray())
            .joinToString("") { "%02x".format(it) }
        val file = File(dir, name)
        if (file.exists()) {
            file.setLastModified(System.currentTimeMillis())
            return file.readBytes()
        }
        val conn = URL(src).openConnection() as HttpURLConnection
        conn.connectTimeout = 15_000
        conn.readTimeout = 30_000
        conn.instanceFollowRedirects = true
        try {
            val code = conn.responseCode
            if (code !in 200..299) throw Exception("HTTP $code")
            val bytes = conn.inputStream.use { it.readBytes() }
            val tmp = File(dir, "$name.tmp${System.nanoTime()}")
            tmp.writeBytes(bytes)
            tmp.renameTo(file)
            trim(dir)
            return bytes
        } finally {
            conn.disconnect()
        }
    }

    /** Deletes the least recently used files beyond [DISK_LIMIT]. */
    @Synchronized
    private fun trim(dir: File) {
        val files = dir.listFiles()?.sortedByDescending { it.lastModified() } ?: return
        var total = 0L
        for (f in files) {
            total += f.length()
            if (total > DISK_LIMIT) f.delete()
        }
    }
}
