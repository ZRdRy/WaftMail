import Testing
import UIKit
import WebKit
@testable import Waft

/// The text of a mail follows the size chosen in the system and in the reader, on every device.
@MainActor @Suite(.serialized) struct TextSizeTests {
    private func opened(_ html: String, _ size: Int, width: CGFloat, changedInPlace: Bool = false) async throws -> MailWebView {
        let mail = MailBody(.letter(html))
        await mail.load(AppModel.shared)
        var page = MailPage()
        if !changedInPlace { page.textSize = size }
        let view = MailWebView.next()
        view.frame = CGRect(x: 0, y: 0, width: width, height: 100)
        view.show(page, of: mail)
        view.layoutIfNeeded()
        for _ in 0..<400 where !mail.isDrawn { try await Task.sleep(for: .milliseconds(25)) }
        if changedInPlace { await view.run("waft.setTextSize(percent)", ["percent": size]) }
        return view
    }

    private func height(_ size: Int, width: CGFloat, changedInPlace: Bool = false) async throws -> Double {
        let view = try await opened("<p id=\"line\" style=\"margin:0\">Hello</p>", size, width: width, changedInPlace: changedInPlace)
        return await view.run("return document.getElementById('line').getBoundingClientRect().height") as? Double ?? 0
    }

    /// The size of the words in each part of the mail, and the height of its lines.
    private func types(in view: MailWebView) async -> [[Double]] {
        await view.run("""
        return [...document.querySelectorAll('#mail *')].map((one) => { const { fontSize, lineHeight } = getComputedStyle(one); return [parseFloat(fontSize), parseFloat(lineHeight) || 0]; })
        """) as? [[Double]] ?? []
    }

    @Test(arguments: [335, 480, 700, 1000] as [CGFloat]) func aLetterGrowsWithTheChosenSize(width: CGFloat) async throws {
        let usual = try await height(100, width: width)
        #expect(usual > 0)
        let larger = try await height(150, width: width), changed = try await height(150, width: width, changedInPlace: true)
        #expect(abs(larger / usual - 1.5) < 0.1, "\(larger) after \(usual)")
        #expect(abs(changed / usual - 1.5) < 0.1, "\(changed) after \(usual)")
    }

    /// From iOS 27.3 on, the web view enlarges a part in another font than the text around it once more, and what is
    /// in that again. Words in bold were twice as large as others then, and three parts in each other eight times.
    @Test(arguments: [90, 135, 200], [false, true]) func everyPartGrowsAlike(size: Int, changedInPlace: Bool) async throws {
        let words = """
        <p>Dear <b>all, <i>this <span style="font-family:Courier">is <small>it</small></span></i></b></p><h2>News</h2><p style="line-height:150%">A <code>b</code></p>\
        <blockquote style="font-size:0.9em">So <strong style="letter-spacing:1px">be it</strong></blockquote>
        """
        for html in [words, "<table width=\"100%\" bgcolor=\"#eeeeee\" style=\"font:14px/20px Arial\"><tr><th>To</th><td>\(words)</td></tr></table>"] {
            let usual = try await types(in: opened(html, 100, width: 402)), other = try await types(in: opened(html, size, width: 402, changedInPlace: changedInPlace))
            #expect(usual.count > 8 && usual.count == other.count)
            for (was, now) in zip(usual, other) {
                #expect(abs(now[0] / was[0] - Double(size) / 100) < 0.02, "\(now[0]) after \(was[0]) in \(html.prefix(6))")
                #expect(was[1] == 0 && now[1] == 0 || abs(now[1] / was[1] - Double(size) / 100) < 0.02, "Lines of \(now[1]) after \(was[1]) in \(html.prefix(6))")
            }
        }
    }
}
