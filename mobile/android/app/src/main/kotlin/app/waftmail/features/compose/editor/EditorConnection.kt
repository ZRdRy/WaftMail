package app.waftmail.features.compose.editor

import android.os.Build
import android.view.inputmethod.ExtractedText
import android.view.inputmethod.ExtractedTextRequest
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputConnectionWrapper
import android.view.inputmethod.SurroundingText
import android.view.inputmethod.TextAttribute
import androidx.annotation.RequiresApi

/** What the keyboard speaks to. It hears nothing of the character at the end, and backspace may mean a format. */
class EditorConnection(target: InputConnection, private val field: EditorField) : InputConnectionWrapper(target, false) {
    // While words are chosen

    override fun setComposingText(text: CharSequence?, caret: Int): Boolean = super.setComposingText(text, caret).also { field.isChoosing = true }
    override fun commitText(text: CharSequence?, caret: Int): Boolean = super.commitText(text, caret).also { field.isChoosing = false }

    override fun setComposingRegion(start: Int, end: Int): Boolean {
        field.isChoosing = false
        return super.setComposingRegion(start, end)
    }

    override fun finishComposingText(): Boolean {
        field.isChoosing = false
        return super.finishComposingText()
    }

    // Newer keyboards call these, which would pass the ones above by.

    @RequiresApi(Build.VERSION_CODES.TIRAMISU)
    override fun setComposingText(text: CharSequence, caret: Int, attribute: TextAttribute?): Boolean = setComposingText(text, caret)

    @RequiresApi(Build.VERSION_CODES.TIRAMISU)
    override fun commitText(text: CharSequence, caret: Int, attribute: TextAttribute?): Boolean = commitText(text, caret)

    @RequiresApi(Build.VERSION_CODES.TIRAMISU)
    override fun setComposingRegion(start: Int, end: Int, attribute: TextAttribute?): Boolean = setComposingRegion(start, end)

    // Backspace

    override fun deleteSurroundingText(before: Int, after: Int): Boolean =
        before == 1 && after == 0 && field.leaveFormat() || super.deleteSurroundingText(before, after)

    override fun deleteSurroundingTextInCodePoints(before: Int, after: Int): Boolean =
        before == 1 && after == 0 && field.leaveFormat() || super.deleteSurroundingTextInCodePoints(before, after)

    // The character at the end

    override fun getTextAfterCursor(count: Int, flags: Int): CharSequence? = super.getTextAfterCursor(count, flags)?.withoutEnd()

    override fun getExtractedText(request: ExtractedTextRequest?, flags: Int): ExtractedText? =
        super.getExtractedText(request, flags)?.also { it.text = it.text?.withoutEnd() }

    @RequiresApi(Build.VERSION_CODES.S)
    override fun getSurroundingText(before: Int, after: Int, flags: Int): SurroundingText? =
        super.getSurroundingText(before, after, flags)?.let { SurroundingText(it.text.withoutEnd(), it.selectionStart, it.selectionEnd, it.offset) }

    private fun CharSequence.withoutEnd(): CharSequence = if (isNotEmpty() && last() == END) subSequence(0, length - 1) else this
}
