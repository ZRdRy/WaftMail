import Foundation
import Testing
@testable import Waft

/// A message's HTML, read into lines that can be edited and written back.
@MainActor struct ComposeHTMLTests {
    /// Drafts the way the computer and other mail programs write them.
    @Test(arguments: [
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
    ])
    func aTextNobodyTouchedGoesBackAsItCame(html: String) {
        #expect(ComposeBody(html: html).html == html)
        // Written out line by line it still says the same.
        let text = RichTextReader.read(html)
        #expect(RichTextReader.read(text.html).plainText == text.plainText)
        #expect(RichTextReader.read(text.html).html == text.html)
    }

    @Test func newLinesAreWrittenForEveryMailProgram() {
        let text = RichText(plain: "你好：\n\n<b> & 5 > 3")
        #expect(text.html == "<div>你好：</div><div><br></div><div>&lt;b&gt; &amp; 5 &gt; 3</div>")
        #expect(text.plainText == "你好：\n\n<b> & 5 > 3")
        #expect(RichTextReader.read(text.html).plainText == text.plainText)
    }

    @Test func spacesSurvive() {
        let text = RichText(plain: "a  b   c ")
        #expect(HTMLText.replacing(RichTextReader.read(text.html).plainText, ["\u{a0}": " "]) == "a  b   c ")
    }

    @Test func linesKnowWhatTheyAre() {
        let text = RichTextReader.read("<h2>题目</h2><ul><li>一</li><li>二</li></ul><blockquote><p>说过</p></blockquote><hr>")
        #expect(text.lines.map(\.text) == ["题目", "一", "二", "说过", ""])
        #expect(text.lines[0].style.kind == .heading(2))
        #expect(LineFormat.bullets.isOn(text.lines[1].style) && LineFormat.bullets.isOn(text.lines[2].style))
        #expect(text.lines[3].style.isQuote)
        #expect(text.lines[4].style.kind == .rule)
    }

    @Test func wordsKnowTheirLooks() {
        let both = "<span style=\"font-weight:700;text-decoration:line-through\">d</span>"
        let text = RichTextReader.read("<p>a<b>b<i>c</i></b>\(both)<a href=\"https://example.com\">e</a></p>")
        let looks = Dictionary(text.lines[0].spans.map { ($0.text, $0.marks.looks) }) { first, _ in first }
        #expect(looks == ["a": [], "b": .bold, "c": [.bold, .italic], "d": [.bold, .strike], "e": []])
        #expect(text.lines[0].spans.last?.marks.link == "https://example.com")
    }

    @Test func thePlainVersionCountsLists() {
        let html = "<div>要带的：</div><ol><li>电脑</li><li>纸<ul><li>A4</li></ul></li></ol><div>谢谢</div>"
        #expect(RichTextReader.read(html).plainText == "要带的：\n1. 电脑\n2. 纸\n  • A4\n谢谢")
    }

    @Test func whatCannotBeEditedStaysWhole() {
        let table = "<table width=\"100%\"><tbody><tr><td style=\"padding:4px\">一</td></tr></tbody></table>"
        var text = RichTextReader.read("<div>上</div>\(table)<div>下</div>")
        #expect(text.lines.contains { $0.style.kind == .island })
        text.lines[0].spans[0].text = "改过"
        #expect(text.html.contains(table))
        #expect(text.html.contains("改过") && text.html.contains("下"))
    }

    @Test(arguments: [
        "<p>open <b>bold", "</div></p>text", "<ul>loose<li>item</ul>after", "<a href='x", "&#xffffff;&nope;&amp", "<table><p>in a table</p></table>", "<<<>>>",
        "<li>no list</li>", "<!-- never closed", "<script>var a = '<p>'</script>after", "", " \n ",
    ])
    func brokenHTMLIsReadCalmly(html: String) {
        let text = RichTextReader.read(html)
        #expect(RichTextReader.read(text.html).plainText == text.plainText)
        #expect(ComposeBody(html: html).html == html)
    }

    // MARK: The parts of a message

    @Test func theSignatureStandsByItself() {
        let html = ComposeBody(text: RichText(plain: "好的"), signature: "沈予安\n远山工作室 · <产品>").html
        #expect(html.hasSuffix("<br/><br/><div style=\"color:#6e6e73;font-size:13px;\">沈予安<br/>远山工作室 · &lt;产品&gt;</div>"))
        let body = ComposeBody(html: html)
        #expect(body.signature == "沈予安\n远山工作室 · <产品>")
        #expect(body.text.plainText == "好的")
        #expect(body.html == html)
    }

    @Test func anotherSignatureLeavesTheRestAlone() {
        var body = ComposeBody(html: ComposeBody(text: RichText(plain: "好的"), signature: "甲", original: quoted("<p>原文</p>")).html)
        body.signature = "乙"
        #expect(body.html == ComposeBody(text: RichText(plain: "好的"), signature: "乙", original: quoted("<p>原文</p>")).html)
        #expect(body.plainText == "好的\n\n乙\n\n在 5月1日，陈禾 写道：\n> 原文")
    }

    @Test(arguments: [
        "<div class=\"gmail_quote\"><div dir=\"ltr\">On Monday wrote:</div><blockquote><p>x</p></blockquote></div>",
        "<blockquote type=\"cite\"><table bgcolor=\"#fff\"><tr><td>designed</td></tr></table></blockquote>",
        "<div id=\"divRplyFwdMsg\"><b>From:</b> somebody</div><div>the rest of it</div>",
    ])
    func anOriginalIsKeptByteForByte(original: String) {
        var body = ComposeBody(html: "<div>我的话</div>" + original)
        #expect(body.original?.html == original)
        #expect(body.text.plainText == "我的话")
        body.text = RichText(plain: "改了")
        #expect(body.html.hasSuffix(original))
        #expect(!body.html.contains("我的话"))
    }

    private func quoted(_ html: String) -> KeptOriginal {
        KeptOriginal(ReplyQuote(attribution: "在 5月1日，陈禾 写道：", html: html, text: "原文"))
    }
}

/// Changing the format of whole lines, and putting text into text.
@MainActor struct ComposeFormatTests {
    private func styles(_ html: String) -> [LineStyle] { RichTextReader.read(html).lines.map(\.style) }

    private func html(_ words: [String], _ styles: [LineStyle]) -> String {
        RichText(lines: zip(words, styles).map { RichLine(style: $1, spans: [RichSpan(text: $0)]) }).html
    }

    @Test func aListIsOneListAndGoesAwayAgain() {
        let plain = styles("<div>一</div><div>二</div><div>三</div>")
        let list = LineFormat.bullets.toggled(in: plain, 0..<2)
        #expect(html(["一", "二", "三"], list) == "<ul><li>一</li><li>二</li></ul><div>三</div>")
        // The next line joins it.
        let longer = LineFormat.bullets.toggled(in: list, 2..<3)
        #expect(html(["一", "二", "三"], longer) == "<ul><li>一</li><li>二</li><li>三</li></ul>")
        let numbered = LineFormat.numbers.toggled(in: longer, 0..<3)
        #expect(html(["一", "二", "三"], numbered) == "<ol><li>一</li><li>二</li><li>三</li></ol>")
        #expect(html(["一", "二", "三"], LineFormat.numbers.toggled(in: numbered, 0..<3)) == "<div>一</div><div>二</div><div>三</div>")
    }

    @Test func aLineTakenOutOfTheMiddleMakesTwoLists() {
        let list = styles("<ol><li>一</li><li>二</li><li>三</li></ol>")
        #expect(html(["一", "二", "三"], LineFormat.numbers.toggled(in: list, 1..<2)) == "<ol><li>一</li></ol><div>二</div><ol><li>三</li></ol>")
    }

    @Test func headingsAndQuotes() {
        let line = styles("<div>题目</div>")
        let heading = LineFormat.heading(2).toggled(in: line, 0..<1)
        #expect(html(["题目"], heading) == "<h2>题目</h2>")
        #expect(html(["题目"], LineFormat.quote.toggled(in: heading, 0..<1)) == "<blockquote><h2>题目</h2></blockquote>")
        #expect(html(["题目"], LineFormat.body.toggled(in: heading, 0..<1)) == "<div>题目</div>")
    }

    @Test func afterAHeadingComesText() {
        let heading = LineFormat.heading(1).toggled(in: [LineStyle()], 0..<1)[0]
        let (upper, lower) = LineFormat.split(heading, isUpperEmpty: false, isLowerEmpty: true)
        #expect(upper.kind == .heading(1) && lower.kind == .text)
    }

    @Test func anEmptyEntryEndsTheList() {
        let list = styles("<ul><li>一</li><li><br></li></ul>")
        #expect(LineFormat.leavesOnReturn(list[1], next: nil))
        #expect(!LineFormat.leavesOnReturn(LineStyle(), next: nil))
        #expect(LineFormat.outdented(list[1], isFirstOfItem: true)?.list == nil)
        #expect(LineFormat.outdented(LineStyle(), isFirstOfItem: true) == nil)
    }

    @Test func pastedLinesContinueTheLineTheyAreIn() {
        var text = RichText(plain: "上午下午")
        let end = text.replace(TextPlace(line: 0, offset: 2)..<TextPlace(line: 0, offset: 2), with: RichText(plain: "十点\n一起吃饭\n"))
        #expect(text.plainText == "上午十点\n一起吃饭\n下午")
        #expect(end == TextPlace(line: 2, offset: 0))
    }

    @Test func aPartAcrossLinesIsReplaced() {
        var text = RichText(plain: "第一行\n第二行\n第三行")
        _ = text.replace(TextPlace(line: 0, offset: 1)..<TextPlace(line: 2, offset: 1), with: RichText(plain: "—"))
        #expect(text.plainText == "第—三行")
        _ = text.replace(TextPlace(line: 0, offset: 0)..<text.end, with: RichText())
        #expect(text.isBlank && text.lines.count == 1)
    }

    @Test func aTypedAddressBecomesALink() {
        #expect(LinkRules.address(" example.com ") == "https://example.com")
        #expect(LinkRules.address("example.com:8080/a") == "https://example.com:8080/a")
        #expect(LinkRules.address("http://example.com") == "http://example.com")
        #expect(LinkRules.address("lin@example.com") == "mailto:lin@example.com")
        #expect(LinkRules.address("javascript:alert(1)") == nil)
        #expect(LinkRules.address("two words") == nil)
        #expect(LinkRules.address("") == nil)
    }
}
