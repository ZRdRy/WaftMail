import Testing
import UIKit
@testable import Waft

/// A mail on pages of another width, or on two in two languages: its paragraphs tell where somebody
/// is, and what stands beside what.
@MainActor @Suite(.serialized) struct BilingualTests {
    let app = AppModel.shared

    init() async throws {
        try #require(try await comesTrue(within: 20) { if case .ready = app.phase { true } else { false } })
    }

    private func loaded(_ html: String) async -> MailBody {
        let mail = MailBody(.letter(html))
        await mail.load(app)
        return mail
    }

    /// Thirty paragraphs of one line up to six.
    private func longLetter() async -> MailBody {
        await loaded((0..<30).map { "<p>\(String(repeating: "Paragraph \($0) goes on. ", count: 1 + $0 % 6 * 2))</p>" }.joined())
    }

    /// Where the words of a paragraph stand on the page, and how tall they are.
    private func box(of paragraph: Int, in view: MailWebView) async throws -> (top: Double, height: Double) {
        let box = try #require(await view.run("""
        const range = document.createRange();
        range.selectNodeContents(document.querySelectorAll("p")[n]);
        const box = range.getBoundingClientRect();
        return [box.top + scrollY, box.height];
        """, ["n": paragraph]) as? [Double])
        return (box[0], box[1])
    }

    private func text(_ view: MailWebView) async -> String { await view.run("return document.getElementById('mail').innerText") as? String ?? "" }

    // MARK: The reader's place

    @Test func aPlaceIsFoundAgainAtAnotherWidth() async throws {
        let mail = await longLetter()
        let view = try await mail.drawn()
        let narrow = try await box(of: 17, in: view)
        let place = try #require(await view.place(at: narrow.top + narrow.height * 0.4))
        guard case .text(17, let share) = place else { return #expect(Bool(false), "It is in another paragraph: \(place)") }
        #expect(abs(share - 0.4) < 0.01)

        let before = mail.height
        view.frame.size.width = 700
        view.layoutIfNeeded()
        #expect(try await comesTrue { mail.height < before - 200 })
        let wide = try await box(of: 17, in: view)
        #expect(wide.top < narrow.top - 100)
        #expect(abs(Double(try #require(await view.top(of: place))) - (wide.top + wide.height * 0.4)) < 1)
    }

    @Test func aPlaceNeedNotBeInTheText() async throws {
        let mail = await longLetter()
        let view = try await mail.drawn()
        #expect(await view.place(at: -30) == .text(-1, -30))
        #expect(await view.top(of: .text(-1, -30)) == -30)
        #expect(await view.top(of: .above(80)) == -80)
        #expect(await view.top(of: .below(20)) == view.bounds.height + 20)
        // The mail was replaced by a shorter one meanwhile.
        #expect(await view.top(of: .text(30, 0.5)) == nil)
    }

    /// As when a display is unfolded: first the page gets wider, then another view draws the mail.
    @Test func theSameLinesStayInView() async throws {
        let mail = await longLetter()
        let page = try Page(mail, width: 335)
        #expect(try await comesTrue { page.isSettled })
        page.scroll(to: 1100)
        #expect(try await comesTrue { mail.place != nil })
        let place = try #require(mail.place)
        #expect(await page.view.place(at: page.line) == place)

        page.lay(720)
        #expect(try await comesTrue { page.isSettled && page.view.bounds.width == 720 })
        #expect(try await comesTrue { await page.stands(at: place) })
        #expect(page.scroller.contentOffset.y < 1000)
        page.view.close()

        let returns = mail.returns
        let other = try Page(mail, width: 500)
        #expect(try await comesTrue { other.isSettled && mail.returns > returns })
        #expect(try await comesTrue { await other.stands(at: place) })
        #expect(mail.place == place)

        // At its top a page opens anyway.
        try await Task.sleep(for: .seconds(1.6))
        other.scroll(to: 0)
        #expect(try await comesTrue { mail.place == nil })
        other.view.close()
    }

    /// Upright, an iPad has all of the mail in view and nothing to scroll. Turned back, it is where
    /// it was.
    @Test func aPlaceOutlivesAPageThatCannotScroll() async throws {
        let mail = await longLetter()
        let page = try Page(mail, width: 500)
        #expect(try await comesTrue { page.isSettled })
        page.scroll(to: 700)
        #expect(try await comesTrue { mail.place != nil })
        let place = try #require(mail.place)

        page.lay(400, height: 6000)
        #expect(try await comesTrue { page.isSettled && page.scroller.contentOffset.y == 0 })
        try await Task.sleep(for: .seconds(1.8))
        // Something else on the page moves it by itself, and back.
        page.scroll(to: 0)
        try await Task.sleep(for: .milliseconds(500))
        #expect(mail.place == place)

        page.lay(500, height: 600)
        #expect(try await comesTrue { await page.stands(at: place) })
        #expect(abs(page.scroller.contentOffset.y - 700) < 2)
        page.view.close()
    }

    @Test func whatWasOpenedOfAQuoteStaysOpen() async throws {
        let mail = await loaded("<p>Yes.</p><blockquote type=\"cite\">\(String(repeating: "<p>Shall we meet?</p>", count: 20))</blockquote>")
        let view = try await mail.drawn()
        #expect(await mail.find("shall we") == 20)
        await mail.goTo(3)
        #expect(try await comesTrue { mail.openQuotes == [0] && mail.height > 500 })
        let height = mail.height, pages = mail.pages

        var page = MailPage()
        (page.isDark, page.openQuotes) = (true, mail.openQuotes)
        view.show(page, of: mail)
        view.layoutIfNeeded()
        #expect(try await comesTrue { mail.pages > pages })
        #expect(mail.height == height)
        #expect(await view.run("return !!document.querySelector('.waft-open')") as? Bool == true)
    }

    // MARK: Two pages beside each other

    /// Both pages of a mail, drawn as wide as on the smallest phones.
    private func pages(of html: String) async throws -> (pair: BilingualPair, written: MailWebView, translated: MailWebView) {
        let pair = BilingualPair(MailTranslation(await loaded(html)))
        var page = MailPage()
        page.isBeside = true
        return (pair, try await pair.original.drawn(page), try await pair.translated.drawn(page))
    }

    /// How far down each paragraph begins.
    private func tops(_ view: MailWebView) async -> [CGFloat] {
        var tops: [CGFloat] = []
        while let top = await view.top(of: .text(tops.count, 0)) { tops.append(top) }
        return tops
    }

    @Test func eachParagraphStandsBesideItsTranslation() async throws {
        let words = String(repeating: "We walked along the harbour. ", count: 5)
        let (pair, written, translated) = try await pages(of: """
        <h2>Good morning everybody</h2><p>\(words)</p><p>One more thing.</p><ul><li>\(words)</li><li>The second point</li></ul>
        <div>\(words)<br><br>The next part of it<br><br>\(words)</div>
        <table border="1"><tr><td>First cell of it</td><td>\(words)</td></tr><tr><td>Third cell of it</td><td>Fourth cell</td></tr></table>
        <p>See you on Friday</p><p>Ana Moreno</p>
        """)
        let content = "return document.getElementById('mail').innerHTML"
        let asWritten = await written.run(content) as? String
        // Some of it gets longer, and some shorter.
        let texts = await pair.translated.paragraphs(for: "zh-CN")
        #expect(texts.count == 14)
        await pair.translated.place(Dictionary(uniqueKeysWithValues: Set(texts).map { text -> (String, String?) in
            (text, text.count > 60 ? "我们沿着港口走。" : String(repeating: "这一段的译文比原来长。", count: 9))
        }))
        let before = (await tops(written), await tops(translated))
        #expect(before.0.count == 14 && before.1.count == 14)
        #expect(zip(before.0, before.1).contains { abs($0 - $1) > 40 })

        await pair.settle()
        #expect(pair.isReady)
        let after = (await tops(written), await tops(translated))
        // The cells of a table stay where the table puts them.
        for n in [0, 1, 2, 3, 4, 5, 6, 7, 12, 13] { #expect(abs(after.0[n] - after.1[n]) < 1, "Paragraph \(n)") }
        let table = "return document.querySelector('table').getBoundingClientRect().top"
        #expect(abs(try #require(await written.run(table) as? Double) - (try #require(await translated.run(table) as? Double))) < 1)
        // Only the page that is ahead waits for the other one.
        #expect(zip(before.0, after.0).allSatisfy { $1 >= $0 - 1 } && zip(before.1, after.1).allSatisfy { $1 >= $0 - 1 })

        // The pages say a little later how tall they have become. Once is enough.
        try await Task.sleep(for: .milliseconds(300))
        let heights = [pair.original.height, pair.translated.height]
        await pair.settle()
        try await Task.sleep(for: .milliseconds(300))
        #expect(heights == [pair.original.height, pair.translated.height])
        #expect(await tops(written) == after.0)
        #expect(await tops(translated) == after.1)

        // Without a translation there is nothing to wait for.
        await pair.translated.showOriginal()
        await pair.settle()
        for view in [written, translated] {
            let now = try #require(await view.run(content) as? String)
            #expect(now.replacing(" style=\"\"", with: "") == asWritten)
        }
    }

    @Test func aDesignedMailStaysAsItWasDesigned() async throws {
        let (pair, written, translated) = try await pages(of: """
        <table width="640" style="width:640px;background:#ffffff"><tr><td style="padding:0 40px"><img src="data:image/gif;base64,R0lGODlhAQABAAAAACw=" \
        width="560" height="90"><p>The exhibition opens on Friday.</p><p>We are looking forward to it.</p></td></tr></table>
        """)
        #expect(pair.original.isSheet)
        let texts = await pair.translated.paragraphs(for: "zh-CN")
        await pair.translated.place([texts[0]: String(repeating: "展览周五开幕。", count: 20)])
        await pair.settle()
        #expect(pair.isReady)
        #expect(await tops(written).last != tops(translated).last)
        #expect(await translated.run("return document.querySelectorAll('.waft-room').length") as? Int == 0)
    }

    @Test func aTranslationComesOnBothPages() async throws {
        let thread = try #require(await app.sample("spring issue"))
        let mail = MailBody(try #require(try await app.core.thread(thread.id, spam: false)?.messages.last))
        await mail.load(app)
        let letter = try await mail.drawn()
        let translation = MailTranslation(mail)
        await translation.look(app)
        #expect(translation.language == "en")

        let pair = BilingualPair(translation)
        var page = MailPage()
        page.isBeside = true
        let written = try await pair.original.drawn(page), translated = try await pair.translated.drawn(page)
        await pair.settle()
        translation.translate(app)
        #expect(try await comesTrue(within: 10) { if case .translated = translation.state { true } else { false } })
        for view in [letter, translated] {
            #expect(await text(view).contains("予安，你好："))
            #expect(await !text(view).contains("Thanks"))
        }
        #expect(await text(written).contains("Hi Yu'an,"))
        await pair.settle()
        for (left, right) in zip(await tops(written), await tops(translated)) { #expect(abs(left - right) < 1) }

        // A page that is drawn when the translation is there has it as well.
        let later = BilingualPair(translation)
        let view = try await later.translated.drawn(page), other = try await later.original.drawn(page)
        await later.settle()
        #expect(await text(view).contains("予安，你好："))
        #expect(await text(other).contains("Hi Yu'an,"))

        translation.showOriginal()
        for view in [letter, view] { #expect(try await comesTrue { await text(view).contains("Thanks for the draft") }) }
        #expect(translation.subject == nil)
    }

    // MARK: Where they lie

    @Test func theFoldLiesBetweenThePages() {
        // An open iPhone Duo, whose bar takes some of the right side.
        let fold = CGRect(x: 455.5, y: 0, width: 40, height: 669)
        for isBent in [false, true] {
            let plan = BilingualPlan(CGSize(width: 867, height: 669), fold: Fold(frame: fold, isBent: isBent))
            #expect(plan.isPair)
            #expect(plan.original.x >= 20 && plan.original.width == plan.translated.width && plan.original.width > 300)
            #expect(plan.original.x + plan.original.width <= fold.minX - 12 && plan.translated.x >= fold.maxX + 12)
            #expect(plan.translated.x + plan.translated.width <= 867)
        }
        // Held the other way, the fold crosses both of them.
        let tall = BilingualPlan(CGSize(width: 669, height: 900), fold: Fold(frame: CGRect(x: 0, y: 455, width: 669, height: 40), isBent: true))
        #expect(tall.isPair && abs(tall.original.x - (669 - tall.translated.x - tall.translated.width)) < 1)
    }

    @Test func linesAreNeverTooLong() {
        let large = BilingualPlan(CGSize(width: 1376, height: 1000), fold: nil)
        #expect(large.original.width == 620 && large.translated.width == 620)
        #expect(large.translated.x - large.original.x - 620 >= 40)
        #expect(abs(large.original.x - (1376 - large.translated.x - 620)) < 1)
        // Folded up there is room for one, in the same place as the other.
        for width in [382.0, 594] {
            let one = BilingualPlan(CGSize(width: width, height: 600), fold: nil)
            #expect(!one.isPair && one.original.x == 20 && one.original.width == width - 40)
        }
    }
}

/// A mail as it stands in the reader: something above it, and a page around both that scrolls.
@MainActor private final class Page {
    let mail: MailBody
    let view = MailWebView.next()
    let scroller = UIScrollView()
    private let window: UIWindow
    private let above: CGFloat = 120
    private var width: CGFloat
    private var height: CGFloat = 600

    init(_ mail: MailBody, width: CGFloat) throws {
        self.mail = mail
        self.width = width
        window = UIWindow(windowScene: try #require(UIApplication.shared.connectedScenes.first as? UIWindowScene))
        scroller.contentInsetAdjustmentBehavior = .never
        scroller.addSubview(view)
        window.addSubview(scroller)
        window.isHidden = false
        view.show(MailPage(), of: mail)
        lay(width)
    }

    deinit { MainActor.assumeIsolated { window.isHidden = true } }

    /// The height the reading line is at, in the mail.
    var line: CGFloat { scroller.contentOffset.y + height / 4 - above }

    func lay(_ width: CGFloat, height: CGFloat? = nil) {
        self.width = width
        self.height = height ?? self.height
        window.frame = CGRect(x: 0, y: 0, width: width, height: self.height)
        scroller.frame = window.bounds
        view.frame = CGRect(x: 0, y: above, width: width, height: max(mail.height, 100))
        scroller.contentSize = CGSize(width: width, height: view.frame.maxY + 300)
        view.layoutIfNeeded()
    }

    /// Follows the height of the mail, as the page in the app does.
    var isSettled: Bool {
        let wasSettled = view.isReady && view.bounds.height == mail.height
        lay(width)
        return wasSettled
    }

    func scroll(to y: CGFloat) { scroller.setContentOffset(CGPoint(x: 0, y: y), animated: false) }

    /// Whether this place is at the reading line.
    func stands(at place: MailPlace) async -> Bool {
        guard isSettled, let top = await view.top(of: place) else { return false }
        return abs(top - line) < 1.5
    }
}
