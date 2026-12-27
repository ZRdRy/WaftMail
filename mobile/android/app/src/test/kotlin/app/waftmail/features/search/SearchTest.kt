package app.waftmail.features.search

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** What a search marks in the text it found. */
class MarkedStringTest {
    private val MarkedString.marks get() = runs.filter { it.isMarked }.map { it.text }

    @Test fun `every place of every word is marked`() {
        val string = MarkedString.of("Invoice 发票_INVOICE.pdf", listOf("invoice", "发票"))
        assertEquals(listOf("Invoice", "发票", "INVOICE"), string.marks)
        assertEquals("Invoice 发票_INVOICE.pdf", string.text)
    }

    @Test fun `overlapping words make one mark`() {
        assertEquals(listOf("子发票"), MarkedString.of("电子发票服务", listOf("发票", "子发")).marks)
        assertEquals(emptyList<String>(), MarkedString.of("没有这个词", listOf("发票", "")).marks)
    }

    @Test fun `accents and wide letters are overlooked, but stay in the text`() {
        assertEquals(listOf("Café"), MarkedString.of("Café ＣＡＦＥ́ 1", listOf("café")).marks.take(1))
        assertEquals(listOf("résumé"), MarkedString.of("my résumé.pdf", listOf("resume")).marks)
        assertEquals("An accent of its own belongs to its letter", listOf("e\u0301te\u0301"), MarkedString.of("l'e\u0301te\u0301 2026", listOf("ete")).marks)
        assertEquals(listOf("Ｗａｆｔ"), MarkedString.of("在 Ｗａｆｔ 里", listOf("waft")).marks)
        assertEquals("What stands before a picture is not moved by it", listOf("发票"), MarkedString.of("🧾 发票", listOf("发票")).marks)
    }

    @Test fun `a snippet is read as the mail code writes it`() {
        val string = MarkedString.ofSnippet("附件为\n  十一月的\u0001发票\u0002，抬头和\u0001税号\u0002")
        assertEquals("附件为 十一月的发票，抬头和税号", string.text)
        assertEquals(listOf("发票", "税号"), string.marks)
    }

    @Test fun `a match far into the text moves to the front`() {
        val chinese = MarkedString.ofSnippet("很长的开头".repeat(10) + "\u0001发票\u0002在后面")
        assertTrue(chinese.text, chinese.text.startsWith("…") && chinese.text.endsWith("发票在后面"))
        assertTrue(chinese.runs[0].text.length < 14)
        val english = MarkedString.ofSnippet("something else ".repeat(8) + "\u0001invoice\u0002")
        assertTrue("Cut between words: ${english.text}", english.runs[0].text in listOf("…something else ", "…else something "))
        assertEquals("Near enough", "In short: ", MarkedString.ofSnippet("In short: \u0001invoice\u0002").runs[0].text)
    }
}

/** Pages and actions a search finds. */
class SearchCommandTest {
    private val all = listOf(
        "flow" to listOf("逐封处理", "清空", "待处理", "focus"), "starred" to listOf("已加星标", "重要", "starred"), "settings" to listOf("设置", "偏好设置", "settings", "sz"),
        "settings.general" to listOf("设置 › 通用", "外观", "深色", "dark"), "settings.ai" to listOf("设置 › AI 与安全", "模型", "security"),
        "settings.reading" to listOf("设置 › 阅读", "远程图片", "images", "trackers"), "settings.writing" to listOf("设置 › 写信与签名", "模板", "signature"),
    ).map { (id, names) -> SearchCommand(id, names[0], 0, names.drop(1)) {} }

    private fun ids(vararg words: String) = SearchCommand.matching(words.asList(), all).map { it.id }

    @Test fun `they are found in any language, the best first`() {
        assertEquals("settings", ids("设置").first())
        assertEquals("settings.general", ids("dark").first())
        assertEquals("settings.general", ids("DARK").first())
        assertEquals(listOf("flow"), ids("逐封"))
        assertEquals("settings.ai", ids("ai").first())
        assertEquals(emptyList<String>(), ids("发票"))
    }

    @Test fun `every word counts`() {
        assertEquals(listOf("settings.writing"), ids("设置", "签名"))
        assertEquals(emptyList<String>(), ids("设置", "发票"))
    }

    @Test fun `few letters must begin a word`() {
        assertEquals("One letter fits half of them", emptyList<String>(), ids("s"))
        assertEquals("Not in the middle of trackers", emptyList<String>(), ids("ck"))
        assertEquals(listOf("settings.reading"), ids("rack"))
        assertEquals(emptyList<String>(), ids())
    }
}

/** What is asked, and what is kept of it. */
class SearchQuestionTest {
    @Test fun `the wide space of a Chinese keyboard parts words too`() {
        assertEquals(listOf("发票", "税号", "11"), SearchQuestion("发票　税号  11").words)
        assertEquals(emptyList<String>(), SearchQuestion(" 　").words)
    }

    @Test fun `a week is today and the six days before`() {
        assertNull(SearchQuestion("发票").since)
        val since = SearchQuestion(filters = listOf(SearchFilter.Week)).since!!
        val days = (System.currentTimeMillis() - since) / 86_400_000.0
        // An hour more or less, where the clocks were changed.
        assertTrue("$days", days > 5.9 && days < 7.1)
    }

    @Test fun `the latest searches are kept once each`() {
        assertEquals(listOf("Invoice", "发票"), SearchModel.latest("Invoice", listOf("发票", "invoice")))
        assertEquals((8 downTo 1).map { "$it" }, SearchModel.latest("8", (7 downTo 0).map { "$it" }))
    }
}
