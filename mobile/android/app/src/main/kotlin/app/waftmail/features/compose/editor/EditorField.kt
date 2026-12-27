package app.waftmail.features.compose.editor

import android.animation.ValueAnimator
import android.annotation.SuppressLint
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.graphics.Canvas
import android.graphics.ColorFilter
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.Rect
import android.graphics.drawable.Drawable
import android.net.Uri
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.view.ActionMode
import android.view.DragEvent
import android.view.Gravity
import android.view.KeyEvent
import android.view.Menu
import android.view.MenuItem
import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.widget.EditText
import androidx.core.view.ViewCompat
import androidx.core.view.inputmethod.EditorInfoCompat
import androidx.core.view.inputmethod.InputConnectionCompat
import app.waftmail.R
import app.waftmail.features.compose.text.Look
import app.waftmail.features.compose.text.html
import app.waftmail.features.compose.text.plainText
import app.waftmail.ui.text

/**
 * The text view a message is written in. The [editor] knows what it says; the view shows that, and tells
 * it what is typed. It grows with its text, and the page around it scrolls.
 */
@SuppressLint("AppCompatCustomView", "ViewConstructor")
class EditorField(context: Context, private val editor: Editor) : EditText(context), Editor.Host {
    private val dress = EditorDress(context)
    private var style: EditorStyle? = null

    /** The letters in the view, with the one at the end that nobody sees. */
    private var said = END.toString()
    private val length get() = said.length - 1
    private var isShowing = false

    /** What is being chosen has changed before. All of that is one step back. */
    var isChoosing = false

    /** Follows the caret, as a place in the view, or the end of the text while the AI writes there. */
    var onCaret: (Rect) -> Unit = {}
    var onTap: () -> Unit = {}

    /** Nothing covers the message. The system looks for itself where a key leads to, and would find the text behind others too. */
    var isInFront = true

    /** A dot beats where the AI is writing. */
    var isWriting = false
        set(value) {
            if (value == field) return
            field = value
            invalidate()
        }

    /** The constructor of the class above already reports a selection. */
    private val isReady: Boolean

    init {
        background = null
        setPadding(0, 0, 0, 0)
        gravity = Gravity.TOP or Gravity.START
        includeFontPadding = false
        inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES or
            InputType.TYPE_TEXT_FLAG_AUTO_CORRECT
        imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_FULLSCREEN
        importantForAutofill = IMPORTANT_FOR_AUTOFILL_NO
        isSaveEnabled = false
        // Never seen: the view is never empty.
        hint = text(R.string.text_3)
        customSelectionActionModeCallback = FormatMenu()
        ViewCompat.setOnReceiveContentListener(this, arrayOf("image/*")) { _, content ->
            val parts = content.partition { it.uri != null }
            parts.first?.let { take(it.clip) }
            parts.second
        }
        setText(said)
        addTextChangedListener(Typing())
        isReady = true
        editor.host = this
    }

    fun set(style: EditorStyle) {
        if (style == this.style) return
        this.style = style
        look(style)
        textCursorDrawable = Caret(style)
        show()
    }

    override fun onSizeChanged(width: Int, height: Int, oldWidth: Int, oldHeight: Int) {
        super.onSizeChanged(width, height, oldWidth, oldHeight)
        // Only objects know how wide the view is.
        if (width != oldWidth) post(::redress)
    }

    // What the editor says

    override fun show() {
        val text = editableText
        val wanted = editor.text.letters
        isShowing = true
        // The rest stays as it is: the keyboard may be in the middle of a word.
        val most = minOf(wanted.length, text.length)
        var same = 0
        while (same < most && wanted[same] == text[same]) same++
        var sameBelow = 0
        while (sameBelow < most - same && wanted[wanted.length - 1 - sameBelow] == text[text.length - 1 - sameBelow]) sameBelow++
        if (same + sameBelow < maxOf(wanted.length, text.length)) text.replace(same, text.length - sameBelow, wanted, same, wanted.length - sameBelow)
        said = wanted
        redress()
        if (selectionStart != editor.start || selectionEnd != editor.end) setSelection(editor.start, editor.end)
        isShowing = false
    }

    private fun redress() {
        style?.let { dress.dress(editableText, editor.text, it, width) }
    }

    // What is typed

    private inner class Typing : TextWatcher {
        private var at = 0
        private var count = 0
        private var words = ""

        override fun beforeTextChanged(text: CharSequence, start: Int, count: Int, after: Int) {}

        /** The keyboard replaces whole words. What stays the same in them keeps its looks. */
        override fun onTextChanged(text: CharSequence, start: Int, before: Int, count: Int) {
            if (isShowing) return
            var from = start
            var to = start + before
            var end = start + count
            while (from < to && from < end && said[from] == text[from]) from++
            while (to > from && end > from && said[to - 1] == text[end - 1]) {
                to--
                end--
            }
            at = from
            this.count = to - from
            words = text.substring(from, end)
        }

        override fun afterTextChanged(text: Editable) {
            if (isShowing) return
            if (at <= length && (count > 0 || words.isNotEmpty())) editor.typed(at, minOf(count, length - at), words, isChoosing)
            val wanted = editor.text.letters
            if (!wanted.contentEquals(text)) return show()
            said = wanted
            redress()
            editor.select(selectionStart, selectionEnd)
        }
    }

    override fun onSelectionChanged(start: Int, end: Int) {
        super.onSelectionChanged(start, end)
        if (!isReady || isShowing || start < 0 || end < 0) return
        if (maxOf(start, end) > length && editableText.length > length) return setSelection(minOf(start, length), minOf(end, length))
        editor.select(minOf(start, end), maxOf(start, end))
    }

    override fun onFocusChanged(isFocused: Boolean, direction: Int, previous: Rect?) {
        super.onFocusChanged(isFocused, direction, previous)
        if (!isReady) return
        editor.onFocus(isFocused)
        // Where the caret is, the system says only once it moves.
        if (isFocused) bringPointIntoView(selectionEnd) else editor.history.pause()
    }

    override fun focus() {
        requestFocus()
    }

    override fun addFocusables(views: ArrayList<View>, direction: Int, mode: Int) {
        if (isInFront) super.addFocusables(views, direction, mode)
    }

    /** A tap into the text, which already has the focus. */
    override fun performClick(): Boolean {
        onTap()
        return super.performClick()
    }

    // The keyboard

    override fun onCreateInputConnection(info: EditorInfo): InputConnection? {
        val own = super.onCreateInputConnection(info) ?: return null
        EditorInfoCompat.setInitialSurroundingText(info, said.dropLast(1))
        EditorInfoCompat.setContentMimeTypes(info, arrayOf("image/*"))
        return InputConnectionCompat.createWrapper(this, EditorConnection(own, this), info)
    }

    /** Backspace takes a list or a heading away before it joins two lines. */
    fun leaveFormat(): Boolean = BaseInputConnection.getComposingSpanStart(editableText) < 0 && editor.leaveFormat()

    override fun onKeyDown(code: Int, event: KeyEvent): Boolean = code == KeyEvent.KEYCODE_DEL && event.hasNoModifiers() && leaveFormat() || super.onKeyDown(code, event)

    override fun onKeyShortcut(code: Int, event: KeyEvent): Boolean {
        val isShifted = event.isShiftPressed
        when {
            code == KeyEvent.KEYCODE_B && !isShifted -> editor.toggle(Look.Bold)
            code == KeyEvent.KEYCODE_I && !isShifted -> editor.toggle(Look.Italic)
            code == KeyEvent.KEYCODE_U && !isShifted -> editor.toggle(Look.Underline)
            code == KeyEvent.KEYCODE_X && isShifted -> editor.toggle(Look.Strike)
            code == KeyEvent.KEYCODE_Z && !isShifted -> editor.history.undo()
            code == KeyEvent.KEYCODE_Z || code == KeyEvent.KEYCODE_Y -> editor.history.redo()
            else -> return super.onKeyShortcut(code, event)
        }
        return true
    }

    // The clipboard

    override fun onTextContextMenuItem(id: Int): Boolean {
        when (id) {
            android.R.id.copy -> {
                copy()
                setSelection(selectionEnd)
            }
            android.R.id.cut -> {
                copy()
                editor.delete()
            }
            android.R.id.paste, android.R.id.pasteAsPlainText -> clipboard.primaryClip?.let { take(it, id == android.R.id.pasteAsPlainText) }
            android.R.id.undo -> editor.history.undo()
            android.R.id.redo -> editor.history.redo()
            else -> return super.onTextContextMenuItem(id)
        }
        return true
    }

    private val clipboard get() = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager

    private fun copy() {
        val part = editor.part(selectionStart, selectionEnd)
        if (part.lines.isNotEmpty()) clipboard.setPrimaryClip(ClipData.newHtmlText("Waft", part.plainText, part.html))
    }

    /** Words go into the text, pictures to the message. */
    private fun take(clip: ClipData, isPlain: Boolean = false) {
        val items = (0..<clip.itemCount).map(clip::getItemAt)
        val pictures = items.mapNotNull { it.uri }.filter { isPicture(it) || clip.description.hasMimeType("image/*") }
        if (pictures.isNotEmpty()) return editor.onPictures(pictures.map(Uri::toString))
        for (item in items) editor.paste(item.coerceToText(context).toString(), item.htmlText, isPlain)
    }

    private fun isPicture(address: Uri) = address.scheme == "content" && context.contentResolver.getType(address)?.startsWith("image/") == true

    // Dragging

    /** The words that may be lifted: a long press on the selection does that. */
    private var lifted: IntRange? = null

    override fun performLongClick(): Boolean {
        lifted = if (hasSelection()) selectionStart..<selectionEnd else null
        return super.performLongClick()
    }

    /** Words go where they are dropped, and the text's own ones move there. Files are for the page around the text. */
    override fun onDragEvent(event: DragEvent): Boolean {
        when (event.action) {
            DragEvent.ACTION_DRAG_STARTED -> if (editor.isLocked || !event.clipDescription.isWords) return false
            DragEvent.ACTION_DROP -> {
                val place = minOf(getOffsetForPosition(event.x, event.y), length)
                val own = lifted?.takeIf { event.localState != null && it.last < length && said.substring(it) == event.clipData.getItemAt(0).text?.toString() }
                if (own != null) {
                    editor.move(own.first, own.last + 1, place)
                } else {
                    editor.select(place, place)
                    take(event.clipData)
                }
                return true
            }
            DragEvent.ACTION_DRAG_ENDED -> lifted = null
        }
        return super.onDragEvent(event)
    }

    private val ClipDescription.isWords get() = hasMimeType("text/*") && !hasMimeType("image/*")

    // The caret

    /** Called when the caret has moved or the text around it has. The page is what scrolls. */
    override fun requestRectangleOnScreen(place: Rect, isImmediate: Boolean): Boolean {
        onCaret(place)
        return false
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val style = style ?: return
        if (isWriting) dot.draw(canvas, layout, length, dress.look(editor.text.lines.size.coerceAtLeast(1) - 1).letters, style)?.let(onCaret)
        if (isWriting && ValueAnimator.areAnimatorsEnabled()) postInvalidateOnAnimation()
    }

    private val dot = WritingDot()

    /** As high as the letters, not as the whole row. */
    private inner class Caret(private val style: EditorStyle) : Drawable() {
        private val paint = Paint(Paint.ANTI_ALIAS_FLAG).also { it.color = style.brand }

        override fun getIntrinsicWidth() = style.px(2f)

        override fun draw(canvas: Canvas) {
            val letters = dress.look(editor.text.place(editor.start).line).letters
            val middle = layout.middle(selectionStart, letters)
            val height = minOf(letters.height * 1.06f, (letters.descent - letters.ascent).toFloat())
            val radius = bounds.width() / 2f
            canvas.drawRoundRect(bounds.left.toFloat(), middle - height / 2, bounds.right.toFloat(), middle + height / 2, radius, radius, paint)
        }

        override fun setAlpha(alpha: Int) {}
        override fun setColorFilter(filter: ColorFilter?) {}

        @Deprecated("The system no longer asks.")
        override fun getOpacity() = PixelFormat.TRANSLUCENT
    }

    // The menu above selected words

    private inner class FormatMenu : ActionMode.Callback {
        private val looks = listOf(text(R.string.bold) to Look.Bold, text(R.string.italic) to Look.Italic, text(R.string.underline) to Look.Underline, text(R.string.strikethrough) to Look.Strike)

        override fun onCreateActionMode(mode: ActionMode, menu: Menu): Boolean {
            if (editor.isLocked || editor.formats.line.isCode) return true
            looks.forEachIndexed { at, (title, _) -> menu.add(GROUP, at, ORDER + at, title) }
            menu.add(GROUP, looks.size, ORDER + looks.size, if (editor.selectedLink == null) text(R.string.add_link) else text(R.string.remove_link))
            return true
        }

        override fun onPrepareActionMode(mode: ActionMode, menu: Menu) = false

        override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean {
            if (item.groupId != GROUP) return false
            when {
                item.itemId < looks.size -> editor.toggle(looks[item.itemId].second)
                editor.selectedLink != null -> editor.setLink(null)
                else -> editor.onLinkRequest()
            }
            return true
        }

        override fun onDestroyActionMode(mode: ActionMode) {}
    }

    override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(info)
        info.text = if (length == 0) hint else said.dropLast(1)
        info.isShowingHintText = length == 0
    }

    fun leave() {
        if (editor.host === this) editor.host = null
        editor.onFocus(false)
    }

    private companion object {
        const val GROUP = 0x77

        /** After cutting and copying, before what other apps offer. */
        const val ORDER = 50
    }
}
