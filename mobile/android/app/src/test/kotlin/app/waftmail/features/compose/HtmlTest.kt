package app.waftmail.features.compose

import app.waftmail.features.compose.text.ComposeBody
import app.waftmail.features.compose.text.HtmlCleaner
import app.waftmail.features.compose.text.HtmlText
import app.waftmail.features.compose.text.HtmlTree
import app.waftmail.features.compose.text.KeptOriginal
import app.waftmail.features.compose.text.LineFormat
import app.waftmail.features.compose.text.LineStyle
import app.waftmail.features.compose.text.Look
import app.waftmail.features.compose.text.ReplyQuote
import app.waftmail.features.compose.text.RichLine
import app.waftmail.features.compose.text.RichSpan
import app.waftmail.features.compose.text.RichText
import app.waftmail.features.compose.text.RichTextReader
import app.waftmail.features.compose.text.TextPlace
import app.waftmail.features.compose.text.end
import app.waftmail.features.compose.text.html
import app.waftmail.features.compose.text.link
import app.waftmail.features.compose.text.list
import app.waftmail.features.compose.text.looks
import app.waftmail.features.compose.text.plainText
import app.waftmail.features.compose.text.replace
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.Instant
import java.time.ZoneId

private fun read(html: String) = RichTextReader.read(html)

/** A message's HTML, read into lines that can be edited and written back. */
class HtmlTest {
    /** Drafts the way the computer and other mail programs write them. */
    @Test fun aTextNobodyTouchedGoesBackAsItCame() {
        val drafts = listOf(
            "<div>你好：</div><div><br></div><div>周四见。</div>",
            "<p>Hello <strong>there</strong>, <em>all</em></p><p>Second</p>",
            "<p><br></p>",
            "one line without any tag",
            "<h1>标题</h1><div>正文</div><hr><div>后面</div>",
            "<ul><li>一</li><li>二<ul><li>二之一</li></ul></li></ul><ol start=\"3\"><li>三</li></ol>",
            "<blockquote><p>引用</p></blockquote>",
            "<pre><code>let a = 1\nlet b = 2</code></pre>",
            "<p><span style=\"color: #e5484d\">红</span> <u>下划线</u> <s>删除线</s></p>",
            "<p>看 <a target=\"_blank\" rel=\"noopener noreferrer nofollow\" href=\"https://example.com/?a=1&amp;b=2\">这里</a>。</p>",
            "<div>图：<img src=\"cid:plan\" alt=\"平面图\" width=\"300\">。</div>",
            "<table><tbody><tr><td>一</td><td>二</td></tr></tbody></table><div>表格下面</div>",
            "<div dir=\"ltr\"><div>a &lt;b&gt; &amp;&nbsp; c</div></div>",
            "<html><head><style>p{margin:0}</style></head><body class=\"x\"><p>hi</p></body></html>",
        )
        for (html in drafts) {
            assertEquals(html, ComposeBody.of(html).html)
            // Written out line by line it still says the same.
            val text = read(html)
            assertEquals(text.plainText, read(text.html).plainText)
            assertEquals(text.html, read(text.html).html)
        }
    }

    @Test fun newLinesAreWrittenForEveryMailProgram() {
        val text = RichText.plain("你好：\n\n<b> & 5 > 3")
        assertEquals("<div>你好：</div><div><br></div><div>&lt;b&gt; &amp; 5 &gt; 3</div>", text.html)
        assertEquals("你好：\n\n<b> & 5 > 3", text.plainText)
        assertEquals(text.plainText, read(text.html).plainText)
    }

    @Test fun spacesSurvive() {
        assertEquals("a  b   c ", read(RichText.plain("a  b   c ").html).plainText)
    }

    @Test fun linesKnowWhatTheyAre() {
        val lines = read("<h2>题目</h2><ul><li>一</li><li>二</li></ul><blockquote><p>说过</p></blockquote><hr>").lines
        assertEquals(listOf("题目", "一", "二", "说过", ""), lines.map { it.text })
        assertEquals(LineStyle.Kind.Heading(2), lines[0].style.kind)
        assertTrue(LineFormat.Bullets.isOn(lines[1].style) && LineFormat.Bullets.isOn(lines[2].style))
        assertTrue(lines[3].style.isQuote)
        assertEquals(LineStyle.Kind.Rule, lines[4].style.kind)
    }

    @Test fun wordsKnowTheirLooks() {
        val both = "<span style=\"font-weight:700;text-decoration:line-through\">d</span>"
        val spans = read("<p>a<b>b<i>c</i></b>$both<a href=\"https://example.com\">e</a></p>").lines[0].spans
        val looks = listOf(emptySet(), setOf(Look.Bold), setOf(Look.Bold, Look.Italic), setOf(Look.Bold, Look.Strike), emptySet())
        assertEquals("abcde".map { it.toString() }.zip(looks), spans.map { it.text to it.marks.looks })
        assertEquals("https://example.com", spans.last().marks.link)
    }

    @Test fun thePlainVersionCountsLists() {
        val html = "<div>要带的：</div><ol><li>电脑</li><li>纸<ul><li>A4</li></ul></li></ol><div>谢谢</div>"
        assertEquals("要带的：\n1. 电脑\n2. 纸\n  • A4\n谢谢", read(html).plainText)
    }

    @Test fun whatCannotBeEditedStaysWhole() {
        val table = "<table width=\"100%\"><tbody><tr><td style=\"padding:4px\">一</td></tr></tbody></table>"
        val text = read("<div>上</div>$table<div>下</div>")
        assertTrue(text.lines.any { it.style.kind == LineStyle.Kind.Island })
        val changed = RichText(listOf(text.lines[0].copy(spans = listOf(RichSpan("改过")))) + text.lines.drop(1))
        assertEquals("<div>改过</div>$table<div>下</div>", changed.html)
    }

    @Test fun brokenHtmlIsReadCalmly() {
        val broken = listOf(
            "<p>open <b>bold", "</div></p>text", "<ul>loose<li>item</ul>after", "<a href='x", "&#xffffff;&nope;&amp", "<table><p>in a table</p></table>", "<<<>>>",
            "<li>no list</li>", "<!-- never closed", "<script>var a = '<p>'</script>after", "", " \n ", "<b><p>a</b>b</p>", "<a href=x>1<a href=y>2</a>", "<svg><path d=x/></svg>y",
        )
        for (html in broken) {
            assertEquals(read(html).plainText, read(read(html).html).plainText)
            assertEquals(html, ComposeBody.of(html).html)
        }
    }

    /** The trees every browser builds. */
    @Test fun crossedTagsAreUntangled() {
        val trees = mapOf(
            "<b><p>a</b>b</p>" to "<b></b><p><b>a</b>b</p>",
            "<p><b>a</p><p>b</b>c</p>" to "<p><b>a</b></p><p><b>b</b>c</p>",
            "<table><tr><td><b>a<td>c</table>d" to "<table><tbody><tr><td><b>a</b></td><td>c</td></tr></tbody></table>d",
            "<table><p>x</p><tr><td>y</table>" to "<p>x</p><table><tbody><tr><td>y</td></tr></tbody></table>",
            "<a href=\"x\">1<a href=\"y\">2</a>3" to "<a href=\"x\">1</a><a href=\"y\">2</a>3",
            "<ul><li>a<li>b</ul>" to "<ul><li>a</li><li>b</li></ul>",
            "a</p>b" to "a<p></p>b",
            "<h1>a<h2>b</h1>c" to "<h1>a</h1><h2>b</h2>c",
        )
        for ((html, tree) in trees) assertEquals(tree, HtmlTree(html).innerHtml)
    }

    @Test fun charactersAreReadByNameAndNumber() {
        assertEquals("<é’€&nope;\ufffd&", HtmlTree("&lt;&eacute;&#8217;&#x80;&nope;&#0;&amp").root.text)
        assertEquals("a=1&b=2", HtmlTree("<a href=\"?a=1&amp;b=2\">").top[0].attribute("href")?.drop(1))
    }

    @Test fun nothingThatActsStays() {
        val html = "<p onclick=\"x()\">a<script>b</script><a href=\"javascript:c\">d</a><img src=\"cid:e\"><img src=\"https://example.com/f.png\" width=\"1\" height=\"1\"></p>"
        assertEquals("<p>a<a>d</a></p>", HtmlCleaner.forward.clean(html))
        val style = "<div style=\"position: fixed; color: red; background: url(javascript:x)\">a</div>"
        assertEquals("<div style=\"color: red\">a</div>", HtmlCleaner.forward.clean(style))
        assertEquals("<div>a</div>", HtmlCleaner.quote.clean(style))
        for (link in listOf("https://example.com", "mailto:a@example.com", "/page", "example.com")) assertTrue(link, HtmlCleaner.isSafeLink(link))
        for (link in listOf("javascript:x", " java\nscript:x", "data:text/html,x", "https://", "https://a b")) assertFalse(link, HtmlCleaner.isSafeLink(link))
    }

    // The parts of a message

    @Test fun theSignatureStandsByItself() {
        val html = ComposeBody(RichText.plain("好的"), "沈予安\n远山工作室 · <产品>").html
        assertTrue(html.endsWith("<br/><br/><div style=\"color:#6e6e73;font-size:13px;\">沈予安<br/>远山工作室 · &lt;产品&gt;</div>"))
        val body = ComposeBody.of(html)
        assertEquals("沈予安\n远山工作室 · <产品>", body.signature)
        assertEquals("好的", body.text.plainText)
        assertEquals(html, body.html)
    }

    @Test fun anotherSignatureLeavesTheRestAlone() {
        val original = KeptOriginal(ReplyQuote("在 5月1日，陈禾 写道：", "<p>原文</p>", "原文"))
        val body = ComposeBody.of(ComposeBody(RichText.plain("好的"), "甲", original).html).copy(signature = "乙")
        assertEquals(ComposeBody(RichText.plain("好的"), "乙", original).html, body.html)
        assertEquals("好的\n\n乙\n\n在 5月1日，陈禾 写道：\n> 原文", body.plainText)
    }

    @Test fun anOriginalIsKeptLetterForLetter() {
        val originals = listOf(
            "<div class=\"gmail_quote\"><div dir=\"ltr\">On Monday wrote:</div><blockquote><p>x</p></blockquote></div>",
            "<blockquote type=\"cite\"><table bgcolor=\"#fff\"><tr><td>designed</td></tr></table></blockquote>",
            "<div id=\"divRplyFwdMsg\"><b>From:</b> somebody</div><div>the rest of it</div>",
        )
        for (original in originals) {
            val body = ComposeBody.of("<div>我的话</div>$original")
            assertEquals(original, body.original?.html)
            assertEquals("我的话", body.text.plainText)
            assertEquals("<div>改了</div>$original", body.copy(text = RichText.plain("改了")).html)
        }
    }

    // The original

    private val chen = person("chenhe@qichuan.example", "陈禾")
    private val shanghai = ZoneId.of("Asia/Shanghai")

    private fun quote(html: String = "", text: String = "", date: Long = 1_777_777_740_000): ReplyQuote? {
        val message = mail(chen, html = html, text = text, date = date)
        return ReplyQuote.of(message, attribution = ReplyQuote.whoWroteWhen(message, "zh-Hans", shanghai) { at, sender -> "在 $at，$sender 写道：" })
    }

    @Test fun theOriginalSaysWhoWroteWhen() {
        val quote = checkNotNull(quote("<p>你好</p><script>x()</script>"))
        assertEquals(ReplyQuote("在 2026年5月3日 11:09，陈禾 <chenhe@qichuan.example> 写道：", "<p>你好</p>", "你好"), quote)
        assertEquals(quote.attribution + "\n> 你好", quote.plainText)
        assertNull(quote())
    }

    @Test fun theOriginalComesBackFromADraft() {
        val quote = checkNotNull(quote("<p>一 <b>二</b></p><blockquote><p>更早</p></blockquote>"))
        val body = ComposeBody.of(ComposeBody(RichText.plain("好"), "沈予安", KeptOriginal(quote)).html)
        assertEquals(quote.block, body.original?.html)
        assertEquals(quote.attribution, body.original?.title)
        assertEquals("沈予安", body.signature)
        assertEquals("好", body.text.plainText)
    }

    @Test fun aPlainMailIsQuotedLineByLine() {
        val quote = checkNotNull(quote(text = "一\n\n二 <三>\n"))
        assertTrue(quote.html.contains("二 &lt;三&gt;"))
        assertTrue(quote.plainText.endsWith("> 一\n>\n> 二 <三>"))
        assertTrue(KeptOriginal(quote).asText.plainText.contains("二 <三>"))
    }

    @Test fun datesReadAsUsual() {
        val date = Instant.ofEpochSecond(1_777_842_300).atZone(ZoneId.of("UTC"))
        val dates = mapOf(
            "zh-CN" to "2026年5月3日 21:05", "zh-Hant" to "2026年5月3日 晚上09:05", "ja" to "2026年5月3日 21:05", "en" to "May 3, 2026 at 09:05 PM",
            "fr" to "3 mai 2026 à 21:05", "es" to "3 may 2026, 21:05",
        )
        for ((language, text) in dates) assertEquals(text, ReplyQuote.date(date, language))
    }

    @Test fun plainTextBecomesParagraphs() {
        assertEquals("<p>a<br>b</p><p>c &amp; &#39;d&#39;</p>", HtmlText.paragraphs("a\r\nb\n\n\nc & 'd'\n \n"))
        assertEquals("", HtmlText.paragraphs(" \n "))
    }
}

/** Changing the format of whole lines, and putting text into text. */
class FormatTest {
    private fun styles(html: String) = read(html).lines.map { it.style }

    private fun html(styles: List<LineStyle>, vararg words: String) = RichText(words.zip(styles) { word, style -> RichLine(style, listOf(RichSpan(word))) }).html

    @Test fun aListIsOneListAndGoesAwayAgain() {
        val list = LineFormat.Bullets.toggled(styles("<div>一</div><div>二</div><div>三</div>"), 0..1)
        assertEquals("<ul><li>一</li><li>二</li></ul><div>三</div>", html(list, "一", "二", "三"))
        // The next line joins it.
        val longer = LineFormat.Bullets.toggled(list, 2..2)
        assertEquals("<ul><li>一</li><li>二</li><li>三</li></ul>", html(longer, "一", "二", "三"))
        val numbered = LineFormat.Numbers.toggled(longer, 0..2)
        assertEquals("<ol><li>一</li><li>二</li><li>三</li></ol>", html(numbered, "一", "二", "三"))
        assertEquals("<div>一</div><div>二</div><div>三</div>", html(LineFormat.Numbers.toggled(numbered, 0..2), "一", "二", "三"))
    }

    @Test fun aLineTakenOutOfTheMiddleMakesTwoLists() {
        val list = LineFormat.Numbers.toggled(styles("<ol><li>一</li><li>二</li><li>三</li></ol>"), 1..1)
        assertEquals("<ol><li>一</li></ol><div>二</div><ol><li>三</li></ol>", html(list, "一", "二", "三"))
    }

    @Test fun headingsAndQuotes() {
        val heading = LineFormat.Heading(2).toggled(styles("<div>题目</div>"), 0..0)
        assertEquals("<h2>题目</h2>", html(heading, "题目"))
        assertEquals("<blockquote><h2>题目</h2></blockquote>", html(LineFormat.Quote.toggled(heading, 0..0), "题目"))
        assertEquals("<div>题目</div>", html(LineFormat.Body.toggled(heading, 0..0), "题目"))
    }

    @Test fun afterAHeadingComesText() {
        val heading = LineFormat.Heading(1).toggled(listOf(LineStyle()), 0..0)[0]
        val (upper, lower) = LineFormat.split(heading, isUpperEmpty = false, isLowerEmpty = true)
        assertEquals(LineStyle.Kind.Heading(1), upper.kind)
        assertEquals(LineStyle.Kind.Text, lower.kind)
    }

    @Test fun anEmptyEntryEndsTheList() {
        val last = styles("<ul><li>一</li><li><br></li></ul>")[1]
        assertTrue(LineFormat.leavesOnReturn(last, null))
        assertFalse(LineFormat.leavesOnReturn(LineStyle(), null))
        assertNull(LineFormat.outdented(last, isFirstOfItem = true)?.list)
        assertNull(LineFormat.outdented(LineStyle(), isFirstOfItem = true))
    }

    @Test fun pastedLinesContinueTheLineTheyAreIn() {
        val place = TextPlace(0, 2)
        val replaced = RichText.plain("上午下午").replace(place, place, RichText.plain("十点\n一起吃饭\n"))
        assertEquals("上午十点\n一起吃饭\n下午", replaced.text.plainText)
        assertEquals(TextPlace(2, 0), replaced.end)
    }

    @Test fun aPartAcrossLinesIsReplaced() {
        val text = RichText.plain("第一行\n第二行\n第三行").replace(TextPlace(0, 1), TextPlace(2, 1), RichText.plain("—")).text
        assertEquals("第—三行", text.plainText)
        val empty = text.replace(TextPlace(0, 0), text.end, RichText()).text
        assertTrue(empty.isBlank && empty.lines.size == 1)
    }
}
