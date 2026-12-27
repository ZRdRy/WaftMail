package app.waftmail.features.compose

import app.waftmail.features.compose.editor.Editor
import app.waftmail.features.compose.editor.EditorHistory.Change
import app.waftmail.features.compose.text.KeptOriginal
import app.waftmail.features.compose.text.LineFormat
import app.waftmail.features.compose.text.Look
import app.waftmail.features.compose.text.ReplyQuote
import app.waftmail.features.compose.text.RichText
import app.waftmail.features.compose.text.RichTextReader
import app.waftmail.features.compose.text.html
import app.waftmail.features.compose.text.link
import app.waftmail.features.compose.text.list
import app.waftmail.features.compose.text.plainText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.random.Random

/** The editor, used the way the keyboard and the buttons do. */
class EditorTest {
    private val editor = Editor()
    private val html get() = editor.text.html

    private fun type(words: String) = words.forEach { editor.typed(editor.start, editor.end - editor.start, it.toString()) }

    private fun backspace() {
        if (editor.leaveFormat()) return
        val from = if (editor.start == editor.end) editor.start - 1 else editor.start
        if (from >= 0) editor.typed(from, editor.end - from, "")
    }

    private fun select(start: Int, length: Int = 0) = editor.select(start, start + length)

    // Typing

    @Test fun typingAndReturn() {
        assertTrue(editor.isEmpty && editor.isBlank)
        type("你好：\n\nBye")
        assertEquals("<div>你好：</div><div><br></div><div>Bye</div>", html)
        assertFalse(editor.isEmpty || editor.isBlank)
        repeat(5) { backspace() }
        assertEquals("你好：", editor.text.plainText)
    }

    @Test fun undoAndRedo() {
        type("abc")
        editor.toggle(LineFormat.Bullets)
        assertEquals("<ul><li>abc</li></ul>", html)
        editor.history.undo()
        assertEquals("<div>abc</div>", html)
        editor.history.undo()
        assertTrue(editor.isEmpty && !editor.history.canUndo)
        editor.history.redo()
        editor.history.redo()
        assertEquals("<ul><li>abc</li></ul>", html)
        assertFalse(editor.history.canRedo)
        type("d")
        assertEquals("• abcd", editor.text.plainText)
        editor.history.undo()
        assertEquals("• abc", editor.text.plainText)
    }

    @Test fun lettersThatAreStillBeingChosen() {
        type("a")
        editor.history.pause()
        editor.typed(1, 0, "ni")
        editor.typed(3, 0, " hao", goesOn = true)
        editor.typed(1, 6, "你好", goesOn = true)
        assertEquals("<div>a你好</div>", html)
        editor.history.undo()
        assertEquals("a", editor.text.plainText)
    }

    @Test fun whileSomethingElseWritesNothingCanBeTyped() {
        type("a")
        editor.isLocked = true
        type("b")
        backspace()
        editor.toggle(LineFormat.Bullets)
        editor.isLocked = false
        type("c")
        assertEquals("<div>ac</div>", html)
    }

    // Looks

    @Test fun boldWhileTyping() {
        type("a")
        editor.toggle(Look.Bold)
        assertEquals(setOf(Look.Bold), editor.formats.looks)
        type("b")
        editor.toggle(Look.Bold)
        type("c")
        assertEquals("<div>a<strong>b</strong>c</div>", html)
        select(0, 3)
        assertTrue(editor.formats.looks.isEmpty())
        editor.toggle(Look.Bold)
        assertEquals("<div><strong>abc</strong></div>", html)
        editor.toggle(Look.Bold)
        assertEquals("<div>abc</div>", html)
    }

    @Test fun aCorrectedWordLooksAsBefore() {
        type("a ")
        editor.toggle(Look.Bold)
        type("teh")
        editor.toggle(Look.Bold)
        editor.typed(3, 2, "he")
        assertEquals("<div>a <strong>the</strong></div>", html)
    }

    @Test fun aLinkEndsWhereItEnds() {
        type("see here")
        select(4, 4)
        editor.setLink("https://example.com")
        select(8)
        type("!")
        val spans = editor.text.lines[0].spans
        assertEquals(listOf("see ", "here", "!"), spans.map { it.text })
        assertTrue(spans[1].marks.link == "https://example.com" && spans[2].marks.isEmpty())
        select(6)
        assertEquals("https://example.com", editor.selectedLink)
        editor.setLink(null)
        assertEquals("<div>see here!</div>", html)
    }

    // Lines

    @Test fun aListGoesOnAndEnds() {
        editor.toggle(LineFormat.Numbers)
        assertFalse(editor.isEmpty)
        type("一\n二\n\n后")
        assertEquals("<ol><li>一</li><li>二</li></ol><div>后</div>", html)
        assertNull(editor.formats.line.list)
    }

    @Test fun backspaceTakesTheFormatFirst() {
        type("上\n题目")
        editor.toggle(LineFormat.Heading(1))
        select(2)
        backspace()
        assertEquals("<div>上</div><div>题目</div>", html)
        backspace()
        assertEquals("<div>上题目</div>", html)
        // Each was one step.
        editor.history.undo()
        editor.history.undo()
        assertEquals("<div>上</div><h1>题目</h1>", html)
    }

    @Test fun aRuleStandsByItselfAndGoesAsAWhole() {
        type("上")
        editor.insertRule()
        type("下")
        assertEquals("<div>上</div><hr><div>下</div>", html)
        select(4)
        backspace()
        assertEquals("<div>上</div><div>下</div>", html)
    }

    @Test fun codeKeepsItsLines() {
        type("a")
        editor.toggle(LineFormat.Code)
        type("\n  b")
        assertEquals("<pre><code>a\n  b</code></pre>", html)
        type("\n\nc")
        assertEquals("<pre><code>a\n  b</code></pre><div>c</div>", html)
    }

    // Ready-made text

    @Test fun pastedTextBringsItsFormat() {
        type("前后")
        select(1)
        editor.paste("一 二", "<p>一<script>x</script> <b>二</b></p>")
        assertEquals("<div>前一 <b>二</b>后</div>", html)
        editor.paste("一 二", "<p>一<script>x</script> <b>二</b></p>", isPlain = true)
        assertEquals("前一 二一 二后", editor.text.plainText)
        assertEquals(7 to 7, editor.start to editor.end)
    }

    @Test fun anAddressPastedOverWordsMakesALink() {
        type("here")
        select(0, 4)
        editor.paste("https://example.com/a")
        assertEquals("here", editor.text.plainText)
        assertEquals("https://example.com/a", editor.text.lines[0].spans[0].marks.link)
    }

    @Test fun whatTheEditorCannotShowStaysWhileTyping() {
        val table = "<table><tbody><tr><td>一</td></tr></tbody></table>"
        editor.load(RichTextReader.read("<div>上</div>$table<div>下</div>"))
        select(1)
        type("面\n")
        assertEquals("<div>上面</div><div><br></div>$table<div>下</div>", html)
        // Beside the table there is no room for words: they get a line of their own.
        select(5)
        type("后")
        assertEquals("<div>上面</div><div><br></div>$table<div>后</div><div>下</div>", html)
    }

    @Test fun wordsMoveInOneStep() {
        type("一二三四")
        editor.toggle(LineFormat.Bullets)
        editor.move(0, 1, 3)
        assertEquals("• 二三一四", editor.text.plainText)
        assertEquals(3, editor.start)
        editor.move(2, 4, 0)
        assertEquals("• 一四二三", editor.text.plainText)
        assertEquals(2, editor.start)
        editor.history.undo()
        editor.history.undo()
        assertEquals("<ul><li>一二三四</li></ul>", html)
    }

    @Test fun undoBringsBackTheOriginal() {
        var original: KeptOriginal? = KeptOriginal(ReplyQuote("", "<p>原文</p>", "原文"))
        editor.readOriginal = { original }
        editor.restoreOriginal = { original = it }
        type("a")
        editor.history.willChange(Change.Command, 0)
        original = null
        editor.history.undo()
        assertTrue(original != null && editor.text.plainText == "a")
    }

    /** Whatever is typed and pressed, the text stays in order. */
    @Test fun anyMixtureOfChanges() {
        val chance = Random(11)
        val formats = listOf(1, 2).map { LineFormat.Heading(it) } + listOf(LineFormat.Body, LineFormat.Quote, LineFormat.Bullets, LineFormat.Numbers, LineFormat.Code)
        val looks = Look.entries - Look.Code
        repeat(200) {
            editor.load(RichText())
            repeat(60) {
                val length = editor.text.length
                when (chance.nextInt(13)) {
                    in 0..3 -> type("字a ")
                    4, 5 -> type("\n")
                    6 -> backspace()
                    7 -> editor.toggle(formats.random(chance))
                    8 -> editor.toggle(looks.random(chance))
                    9 -> chance.nextInt(length + 1).let { select(it, chance.nextInt(length - it + 1)) }
                    10 -> if (chance.nextBoolean()) editor.history.undo() else editor.history.redo()
                    11 -> editor.move(editor.start, editor.end, chance.nextInt(length + 1))
                    else -> if (chance.nextBoolean()) editor.insertRule() else editor.insert(RichTextReader.read("<ul><li>x</li></ul><table><tr><td>y</td></tr></table>"))
                }
                val text = editor.text
                assertTrue(editor.end <= text.length)
                assertEquals(html, text.plainText, RichTextReader.read(html).plainText)
            }
        }
    }
}
