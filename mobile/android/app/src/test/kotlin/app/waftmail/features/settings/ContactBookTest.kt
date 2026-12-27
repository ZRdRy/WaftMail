package app.waftmail.features.settings

import app.waftmail.core.ContactSuggestion
import java.nio.charset.Charset
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The contacts as the mail code hands them over, and files that come from other apps. */
class ContactBookTest {
    private fun book(rows: List<Pair<String, String>>, vararg suggested: ContactSuggestion, spell: (String) -> String = { it }) = ContactBook.of(
        // As the mail code writes them, for spreadsheets as well.
        "\uFEFFName,Email\r\n" + rows.joinToString("") { (name, email) -> "\"${name.replace("\"", "\"\"")}\",$email\r\n" }, suggested.asList(), spell,
    )

    @Test fun `everyone is listed once`() {
        val rows = listOf("Zoe" to "zoe@example.com", "Ada" to "ada@example.com", "" to "notes@example.com", "Ben" to "ben@example.com")
        val book = book(
            rows, ContactSuggestion("ben@example.com", "Ben", 7), ContactSuggestion("zoe@example.com", "Zoe", 3), ContactSuggestion("ben@example.com", "Benjamin", 2),
            ContactSuggestion("ada@example.com", "Ada", 0), ContactSuggestion("gone@example.com", "Gone", 9),
        )
        assertEquals("Those written with most come first", listOf("Ben", "Zoe"), book.frequent.map { it.title })
        assertEquals("Without mail nobody is written with most", listOf("Ada", "notes@example.com"), book.others.map { it.title })
        assertEquals(rows.size, book.count)
    }

    @Test fun `odd names survive the way through the file`() {
        val names = mapOf(
            "comma" to "Lin, Xiaowen", "quote" to "周 \"老\" 宁", "apostrophe" to "'t Hooft", "lines" to "两行\n名字", "accent" to "\u0301E", "none" to "",
        )
        // What a spreadsheet would take for a formula has an apostrophe in front.
        val formulas = mapOf("sum" to "=SUM(A1)", "wide" to "＋86", "minus" to " -1", "quoted" to "'=1")
        val book = book(names.map { (address, name) -> name to "$address@import.example" } + formulas.map { (address, name) -> "'$name" to "$address@import.example" })
        for ((address, name) in names + formulas) assertEquals(address, name, book.others.first { it.email == "$address@import.example" }.name)
        assertEquals(names.size + formulas.size, book.count)
    }

    @Test fun `a chinese name is found by its sound`() {
        val book = book(listOf("林晓雯" to "x@studio.example", "Zoë" to "z@example.com")) { if (it == "林晓雯") "lin xiao wen" else it }
        for (typed in listOf("林", "晓雯 ", "lin", "LinXiao", "xiao wen", "ＳＴＵＤＩＯ")) assertEquals(typed, listOf("林晓雯"), book.matching(typed).others.map { it.name })
        assertEquals(listOf("Zoë"), book.matching("zoe").others.map { it.name })
        assertEquals(0, book.matching("zhou").count)
        assertEquals(2, book.matching(" ").count)
    }

    @Test fun `files are read in the encoding they were written in`() {
        val text = "姓名,邮箱\n周宁,zhou@example.com"
        for (encoding in listOf(Charsets.UTF_8, Charsets.UTF_16, Charset.forName("GB18030"))) assertEquals(encoding.name(), text, ContactBook.text(text.toByteArray(encoding)))
        assertTrue("With the mark of its byte order", ContactBook.text(byteArrayOf(-1, -2) + text.toByteArray(Charsets.UTF_16LE)) == text)
    }
}
