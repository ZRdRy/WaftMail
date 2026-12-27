import Network
import Testing
import UIKit
import WebKit
@testable import Waft

/// Mail in the web view it is read in: what a sender may not do there, and how it is laid out.
@MainActor @Suite(.serialized) struct ReaderMailPageTests {
    let app = AppModel.shared

    init() async throws {
        let end = Date.now.addingTimeInterval(20)
        while Date.now < end {
            if case .ready = app.phase { return }
            try await Task.sleep(for: .milliseconds(50))
        }
        Issue.record("The fictional mailbox did not open")
    }

    private func opened(_ html: String, page: MailPage = MailPage()) async throws -> (mail: MailBody, view: MailWebView) {
        let mail = MailBody(.letter(html))
        await mail.load(app)
        return (mail, try await mail.drawn(page))
    }

    // MARK: What a sender may not do

    /// The mail code takes all of this out. Should it ever miss something, the page still stands.
    @Test func aPageThatWasNotCleanedCanDoNothing() async throws {
        let ran = "document.documentElement.dataset.ran = 1"
        let view = MailWebView.next()
        view.frame = CGRect(x: 0, y: 0, width: 335, height: 100)
        view.loadHTMLString(MailPage().document("""
        <p>Hello</p><script>\(ran)</script><img src="x" onerror="\(ran)"><svg onload="\(ran)"></svg><style onload="\(ran)">p{}</style>
        <a id="one" href="javascript:void(\(ran))">one</a><a id="two" href="https://example.com/" onclick="\(ran)">two</a>
        <iframe srcdoc="<script>parent.\(ran)</script>"></iframe><iframe id="frame" src="https://example.com/"></iframe>
        <form id="form" action="https://example.com/"><input name="a" autofocus onfocus="\(ran)"></form>
        <meta http-equiv="refresh" content="0;url=https://example.com/"><base href="https://example.com/"><p>Bye</p>
        """), baseURL: nil)
        for _ in 0..<200 {
            if await view.run("return document.documentElement.className") as? String == "letter" { break }
            try await Task.sleep(for: .milliseconds(25))
        }
        await view.run("document.getElementById('one').click(); document.getElementById('two').click()")
        #expect(await view.run("document.getElementById('form').submit(); return true") as? Bool == true)
        try await Task.sleep(for: .seconds(1))
        #expect(await view.run("return document.documentElement.dataset.ran ?? 'nothing'") as? String == "nothing")
        #expect(await view.run("return location.href") as? String == "about:blank")
        #expect(await view.run("return document.getElementById('mail').firstChild.textContent") as? String == "Hello")
    }

    /// Not even without the page's own policy, which would stop this one before.
    @Test func thePageHasNoWayToTheNetwork() async throws {
        let door = try await Door()
        let html = "<img src=\"http://127.0.0.1:\(door.port)/a.png\"><p>Hello</p>"
        let (_, view) = try await opened("<p>Hello</p>")
        view.loadHTMLString(html, baseURL: nil)
        try await Task.sleep(for: .seconds(1))
        #expect(door.visits == 0)
        // Any other web view does get there.
        let other = WKWebView()
        other.loadHTMLString(html, baseURL: nil)
        #expect(try await comesTrue { door.visits > 0 })
    }

    @Test func picturesOnTheNetworkWaitForTheReader() async throws {
        let (mail, view) = try await opened("<p>Hello</p><img src=\"https://images.example.com/a.png\" width=\"120\" height=\"80\">")
        #expect(mail.content.remotePictures == 1)
        #expect(!mail.showsPictures)
        let source = "return document.querySelector('img').src"
        #expect(try #require(await view.run(source) as? String).hasPrefix("data:image/svg+xml"))
        #expect(await view.run("return document.documentElement.outerHTML.includes('//images.example.com')") as? Bool == false)

        var page = MailPage()
        page.showsRemote = true
        view.show(page, of: mail)
        try await Task.sleep(for: .milliseconds(100))
        // Asked for by the app, which only answers with a picture: here nobody has one, and the box is back.
        try await Task.sleep(for: .seconds(1))
        #expect(try #require(await view.run(source) as? String).hasPrefix("data:image/svg+xml"))
    }

    // MARK: Layout

    @Test func aPageMadeForADeskFitsThePhone() async throws {
        let text = String(repeating: "The exhibition opens on Friday. ", count: 12)
        let (mail, view) = try await opened("""
        <table width="640" cellpadding="0" style="width:640px;background:#ffffff"><tr><td style="padding:0 40px">
        <table width="560"><tr><td width="280"><img src="data:image/gif;base64,R0lGODlhAQABAAAAACw=" width="280" height="90"></td><td width="280">\(text)</td></tr></table>
        <p style="font-size:15px;white-space:nowrap">\(text)</p></td></tr></table>
        """)
        #expect(mail.isSheet)
        #expect(await view.run("return document.documentElement.scrollWidth <= document.documentElement.clientWidth") as? Bool == true)
        #expect(mail.height > 200 && mail.height < 2000)
    }

    /// A box as tall as its window would grow with it for ever. The data of a picture may hold the same letters.
    @Test func heightsOfTheWindowAreReplacedButNotInPictures() async throws {
        // One dot, and after it bytes that are none of it.
        let picture = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR42mP4DwABAQEAHLCMmQAAAABJRU5ErkJgggAA9vh+0vh/"
        let (_, view) = try await opened("<div style=\"background-image:url(\(picture));min-height:50vh\">Hello</div>")
        let box = "return document.querySelector('#mail [style]').style"
        #expect(await view.run("\(box).backgroundImage") as? String == "url(\"\(picture)\")")
        #expect(await view.run("\(box).minHeight") as? String == "400px")
    }

    @Test func aLetterEndsWithItsLastLine() async throws {
        let (short, _) = try await opened("<div>Hello</div>")
        let (padded, _) = try await opened("<div>Hello</div><div><br></div><p>&nbsp;</p><br><br>")
        #expect(!short.isSheet)
        #expect(short.height == padded.height)
        #expect(short.height < 40)
    }

    @Test func theHeightIsAskedForOnceAndForAll() async throws {
        // Boxes as tall as the window would grow with it.
        let (mail, _) = try await opened("<div style=\"min-height:100vh\"><p>Hello</p></div>")
        let height = mail.height
        try await Task.sleep(for: .milliseconds(400))
        #expect(mail.height == height)
        #expect(height < 1000)
    }

    @Test func quotedMailIsFoldedUntilItIsWanted() async throws {
        let html = "<p>Yes.</p><blockquote type=\"cite\">" + String(repeating: "<p>Shall we meet?</p>", count: 20) + "</blockquote>"
        let (folded, view) = try await opened(html)
        var page = MailPage()
        page.opensQuotes = true
        let (open, _) = try await opened(html, page: page)
        #expect(folded.height < 120)
        #expect(open.height > 500)
        // Words in it are found, and it opens to show them.
        #expect(await folded.find("shall we") == 20)
        await folded.goTo(3)
        #expect(await view.run("return !!document.querySelector('.waft-open')") as? Bool == true)
    }

    // MARK: Finding words

    @Test func wordsAreFoundAcrossElementsAndInAnyCase() async throws {
        let (mail, view) = try await opened("<p>The <b>Spring</b> issue, the spring\nissue; the sp<i>ring</i>&nbsp;ISSUE.</p><p>ＡＩ 与评审</p><p>spring</p><p>issue</p>")
        #expect(await mail.find("spring issue") == 3)
        #expect(await mail.find("ai") == 1)
        #expect(await mail.find("评审") == 1)
        #expect(await mail.find("winter") == 0)
        #expect(await mail.find("  ") == 0)
        // The marks are not part of the mail.
        #expect(await view.run("return document.querySelectorAll('mark').length") as? Int == 0)
    }

    /// On the screen, that is: the page alone would say so too early.
    @Test func theMarksGoWithTheWords() async throws {
        let (mail, view) = try await opened("<p>Spring</p><p>Another line</p>")
        let window = UIWindow(windowScene: try #require(UIApplication.shared.connectedScenes.first as? UIWindowScene))
        window.frame = CGRect(x: 0, y: 0, width: 335, height: 100)
        window.backgroundColor = .white
        window.addSubview(view)
        window.isHidden = false
        defer { window.isHidden = true }

        #expect(await mail.find("spring") == 1)
        #expect(try await comesTrue { window.shows(0xffe28a) })
        await mail.goTo(0)
        #expect(try await comesTrue { window.shows(0xff9f2e) })
        await mail.goTo(nil)
        #expect(try await comesTrue { !window.shows(0xff9f2e) && window.shows(0xffe28a) })
        #expect(await mail.find("") == 0)
        #expect(try await comesTrue { !window.shows(0xffe28a) })
    }

    @Test func aPlaceInAShrunkTableIsWhereItIsSeen() async throws {
        let cells = (1...6).map { "<td style=\"padding:8px\">Column\($0)</td>" }.joined()
        let rows = String(repeating: "<tr>\(cells)</tr>", count: 40)
        let (mail, view) = try await opened("<table border=\"1\">\(rows)<tr><td colspan=\"6\">needle</td></tr></table>")
        #expect(await mail.find("needle") == 1)
        let place = try #require(await view.run("return waft.goTo(0)") as? [String: Double])
        let top = try #require(place["top"]), height = try #require(place["height"])
        #expect(top + height <= mail.height)
        #expect(top > mail.height - 60)
    }

    @Test func aPlaceBesideTheScreenIsBroughtIntoView() async throws {
        let cells = (1...12).map { "<td nowrap style=\"padding:8px\">Amount number \($0)</td>" }.joined()
        let rows = String(repeating: "<tr>\(cells)</tr>", count: 6)
        let (mail, view) = try await opened("<table border=\"1\" width=\"1600\">\(rows)<tr><td colspan=\"11\">x</td><td>needle</td></tr></table>")
        #expect(await mail.find("needle") == 1)
        await mail.goTo(0)
        // The table scrolls by itself, the page around it does not.
        #expect(try #require(await view.run("return document.querySelector('.waft-table').scrollLeft") as? Double) > 100)
        #expect(await view.run("return document.documentElement.scrollWidth <= document.documentElement.clientWidth") as? Bool == true)
        #expect(await view.run("return scrollX") as? Int == 0)
    }

    // MARK: Translating in place

    @Test func aTranslationKeepsTheMailsOwnElements() async throws {
        let (mail, view) = try await opened("""
        <p>Please <a href="https://example.com/notes">read the notes</a> before <b>Friday</b>.</p><p>这一段已经是中文，不用翻译。</p>
        """)
        let content = "return document.getElementById('mail').innerHTML"
        let before = await view.run(content) as? String
        let texts = await mail.paragraphs(for: "zh-CN")
        #expect(texts == ["Please <a i=\"0\">read the notes</a> before <b i=\"1\">Friday</b>."])

        let answer = "<b i=\"1\">周五</b>前请<a i=\"0\" href=\"https://example.net\">阅读笔记</a>。<script>1</script><img src=x onerror=1><a href=\"https://example.net\">点我</a>"
        await mail.place([texts[0]: answer])
        let translated = try #require(await view.run(content) as? String)
        #expect(translated.contains("<b>周五</b>前请<a href=\"https://example.com/notes\">阅读笔记</a>。"))
        #expect(!translated.contains("example.net") && !translated.contains("<script") && !translated.contains("onerror"))

        await mail.showOriginal()
        #expect(await view.run(content) as? String == before)
    }

    @Test func aParagraphWithoutATranslationStaysAsItWas() async throws {
        let (mail, view) = try await opened("<p>Good morning everybody</p><p>See you on Friday</p>")
        let texts = await mail.paragraphs(for: "zh-CN")
        #expect(texts == ["Good morning everybody", "See you on Friday"])
        await mail.place([texts[0]: nil, texts[1]: "周五见"])
        #expect(await view.run("return document.getElementById('mail').innerText") as? String == "Good morning everybody\n\n周五见")
    }
}

extension MailBody {
    /// Draws it as the reader does, as wide as on the smallest phones. The view has to be kept for
    /// as long as the page is used.
    func drawn(_ page: MailPage = MailPage()) async throws -> MailWebView {
        let view = MailWebView.next()
        view.frame = CGRect(x: 0, y: 0, width: 335, height: 100)
        view.show(page, of: self)
        view.layoutIfNeeded()
        for _ in 0..<400 where !isDrawn { try await Task.sleep(for: .milliseconds(25)) }
        try #require(isDrawn)
        return view
    }
}

private extension UIWindow {
    /// Whether a good part of what is on the screen has this colour.
    func shows(_ hex: Int) -> Bool {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let picture = UIGraphicsImageRenderer(bounds: bounds, format: format).image { _ in drawHierarchy(in: bounds, afterScreenUpdates: true) }
        let width = Int(bounds.width), height = Int(bounds.height)
        var pixels = [UInt8](repeating: 0, count: width * height * 4)
        guard let image = picture.cgImage, let context = CGContext(
            data: &pixels, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
            space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ) else { return false }
        context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        let wanted = [hex >> 16, hex >> 8, hex].map { $0 & 0xff }
        let found = stride(from: 0, to: pixels.count, by: 4).count { at in (0..<3).allSatisfy { abs(Int(pixels[at + $0]) - wanted[$0]) < 12 } }
        return found > 100
    }
}

extension MessageDetail {
    static func letter(_ html: String, id: String = UUID().uuidString) -> MessageDetail {
        MessageDetail(
            id: id, threadId: "test", accountId: "test", rfcMessageId: "", subject: "", snippet: "", from: Participant(name: "Ana", email: "ana@example.com"),
            to: [], cc: [], bcc: [], date: 0, isUnread: false, isStarred: false, isAnswered: false, isSent: false, isDraft: false, isSpam: false,
            htmlBody: html, textBody: "", trackerCount: 0, trackerVendors: [], attachments: []
        )
    }
}

/// A server on this device that turns everyone away and only counts who came.
@MainActor private final class Door {
    private let listener: NWListener
    private(set) var visits = 0
    var port: UInt16 { listener.port?.rawValue ?? 0 }

    init() async throws {
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
        listener = try NWListener(using: parameters)
        listener.newConnectionHandler = { [weak self] visitor in
            visitor.cancel()
            Task { @MainActor [weak self] in self?.visits += 1 }
        }
        listener.start(queue: .main)
        guard try await comesTrue({ self.port != 0 }) else { throw URLError(.cannotConnectToHost) }
    }

    deinit { listener.cancel() }
}
