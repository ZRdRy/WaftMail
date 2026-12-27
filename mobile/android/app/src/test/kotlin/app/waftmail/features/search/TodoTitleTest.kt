package app.waftmail.features.search

import androidx.compose.foundation.text.input.TextFieldState
import org.junit.Assert.assertEquals
import org.junit.Test

/** What becomes of the words of a to-do while they are typed or pasted. */
class TodoTitleTest {
    private fun typed(words: String) = TextFieldState().apply {
        edit {
            append(words)
            with(TodoTitle) { transformInput() }
        }
    }.text.toString()

    @Test fun `they stay on one line`() = assertEquals("给栖川 设计 回电话", typed("给栖川\n设计\n回电话"))

    @Test fun `they are no longer than the mail code keeps`() {
        assertEquals("字".repeat(160), typed("字".repeat(200)))
        assertEquals("字".repeat(160), typed("字".repeat(160)))
    }
}
