import SwiftUI
import Testing
import WebKit
@testable import Waft

/// The colours of a mail, read off the screen. In the dark, its words have to stand out from
/// whatever is painted behind them; by day it looks as its sender made it.
@MainActor @Suite(.serialized) struct ReaderMailColoursTests {
    let app = AppModel.shared

    init() async throws {
        try #require(try await comesTrue(within: 20) { if case .ready = app.phase { true } else { false } })
    }

    // MARK: Words

    nonisolated struct Letter: CustomTestStringConvertible {
        var testDescription: String
        /// With one paragraph, which can be read well on a white screen.
        var html: String

        init(_ description: String, _ html: String) { (testDescription, self.html) = (description, html) }
    }

    nonisolated static let letters = [
        Letter("the colour around it once more", "<div style=\"background:#ffffff;color:#00000f\"><p style=\"color:#00000f\">Words</p></div>"),
        Letter("the same from a style sheet", "<style>.page, .page p { color: #00000f }</style><table class=\"page\" bgcolor=\"#ffffff\"><tr><td><p>Words</p></td></tr></table>"),
        Letter("an attribute", "<div style=\"background:#ffffff\"><font color=\"#000000\"><p style=\"color:#000000\">Words</p></font></div>"),
        Letter("filled letters", "<div style=\"background:#ffffff\"><p style=\"color:#eeeeee;-webkit-text-fill-color:#111111\">Words</p></div>"),
        Letter("colours in lab", "<div style=\"background:color(display-p3 1 1 1);color:lab(5% 0 0)\"><p style=\"color:oklch(0.2 0.02 260)\">Words</p></div>"),
        Letter("a block in a line", "<div style=\"background:#f4f4f4\"><span style=\"background:#fff3a0\"><div><p style=\"color:#111111\">Words</p></div></span></div>"),
        Letter("a gradient", "<div style=\"background:linear-gradient(#ffffff, #eef2f7)\"><p style=\"color:#1a1a1a\">Words</p></div>"),
        Letter("a white picture", "<div style=\"background:#ffffff url(cid:paper) center top / auto repeat;color:#111111\"><p style=\"color:#111111\">Words</p></div>"),
        Letter("a white picture in an attribute", "<table width=\"100%\" background=\"cid:paper\"><tr><td><p style=\"color:#111111\">Words</p></td></tr></table>"),
        Letter("a photo", "<div style=\"background:url(cid:sky) center / cover\"><p style=\"color:#101820\">Words</p></div>"),
        Letter("a dark picture", "<div style=\"background:url(cid:night) center / cover\"><p style=\"color:#ffffff\">Words</p></div>"),
        Letter("a dark picture that is not there", "<div style=\"background:url(https://images.example.com/night.jpg) center / cover\"><p style=\"color:#ffffff\">Words</p></div>"),
        Letter("a dark box", "<div style=\"background:#101820\"><p style=\"color:#ffffff\">Words</p></div>"),
        Letter("a yellow box", "<div style=\"background:#ffd400\"><p style=\"color:#1a1a1a\">Words</p></div>"),
        Letter("a dark page", "<html><body bgcolor=\"#101820\" text=\"#ffffff\"><p>Words</p></body></html>"),
        Letter("a dark page in a style sheet", "<body><style>body { background: #101820; color: #ffffff }</style><p>Words</p></body>"),
        Letter(
            "rules of its own for the dark",
            "<style>@media (prefers-color-scheme: dark) { .page { background: #ffffff !important } .page p { color: #101010 !important } }</style>"
                + "<div class=\"page\" style=\"background:#ffffff\"><p style=\"color:#222222\">Words</p></div>"
        ),
    ]

    @Test(arguments: letters, [false, true]) func wordsStandOut(_ letter: Letter, isDark: Bool) async throws {
        let mail = try await Shown(letter.html, isDark: isDark, app: app)
        defer { mail.close() }
        #expect(try await mail.contrast(of: "p") >= 4.5)
    }

    /// Some programs write a photo right into the mail, all of its megabytes.
    @Test func wordsStandOutOnALargePhoto() async throws {
        let mail = try await Shown("<div style=\"background:url(\(Shown.largePhoto)) center / cover\"><p style=\"color:#101820\">Words</p></div>", isDark: true, app: app)
        defer { mail.close() }
        let shows = "return getComputedStyle(document.querySelector('#mail [style]')).backgroundImage.length > 4e6"
        #expect(try await comesTrue { await mail.view.run(shows) as? Bool == true })
        #expect(try await mail.contrast(of: "p", waitingFor: .infinity) >= 4.5)
    }

    /// Such as the line for the list, or words that are only there for a filter.
    @Test func whatIsHiddenByDayStaysHidden() async throws {
        let mail = try await Shown("<div style=\"background:#ffffff\"><h1 style=\"color:#111111\">Words</h1><p style=\"color:#ffffff\">Hidden</p></div>", isDark: true, app: app)
        defer { mail.close() }
        #expect(try await mail.contrast(of: "h1") >= 4.5)
        #expect(try await mail.contrast(of: "p", waitingFor: 1.3) < 1.3)
    }

    @Test func byDayNothingIsWrittenIntoAMail() async throws {
        let mail = try await Shown(
            "<div style=\"background:#ffffff url(cid:paper)\"><p style=\"color:#333333\">Words</p><img src=\"cid:mark\" width=\"120\" height=\"30\" style=\"border:0\"></div>",
            isDark: false, app: app
        )
        defer { mail.close() }
        #expect(try await mail.contrast(of: "p") >= 4.5)
        #expect(await mail.style(of: "p") == "color:#333333")
        #expect(await mail.style(of: "img") == "border:0")
    }

    // MARK: Drawings

    /// A logo is made for white paper, and often has no ground of its own.
    @Test(arguments: ["mark", "emblem"]) func logosAreNotLost(_ name: String) async throws {
        let mail = try await Shown("<div style=\"background:#ffffff\"><p>Words</p><img src=\"cid:\(name)\" width=\"120\" height=\"30\"></div>", isDark: true, app: app)
        defer { mail.close() }
        #expect(try await mail.contrast(of: "img") >= 4.5)
    }

    @Test func photosStayAsTheyAre() async throws {
        let mail = try await Shown("<div style=\"background:#ffffff\"><p>Words</p><img src=\"cid:night\" width=\"120\" height=\"30\" style=\"border:0\"></div>", isDark: true, app: app)
        defer { mail.close() }
        #expect(try await mail.contrast(of: "p") >= 4.5)
        #expect(await mail.view.run("return document.querySelector('img').naturalWidth") as? Int == 40)
        #expect(await mail.view.run("const { filter, backgroundColor } = getComputedStyle(document.querySelector('img')); return [filter, backgroundColor]") as? [String] == ["none", "rgba(0, 0, 0, 0)"])
    }

    /// Also when they are asked for only later, and when the paragraph they are in was translated.
    @Test(arguments: [false, true]) func picturesFromTheNetworkShow(isDark: Bool) async throws {
        let picture = "<img src=\"https://images.example.test/cold-start.png\" width=\"120\" height=\"50\">"
        let mail = try await Shown("<div style=\"background:#ffffff\"><p>\(picture)</p><p>Good morning everybody \(picture)</p></div>", isDark: isDark, app: app)
        defer { mail.close() }
        let texts = await mail.mail.paragraphs(for: "zh-CN")
        await mail.mail.place([try #require(texts.first): "大家早上好 <img i=\"0\">"])

        mail.mail.showPictures()
        mail.page.showsRemote = true
        mail.view.show(mail.page, of: mail.mail)
        let seen = "return Array.from(document.querySelectorAll('img')).filter((one) => one.offsetWidth).map((one) => one.src.startsWith('waft-picture:') && one.naturalWidth > 1)"
        #expect(try await comesTrue { await mail.view.run(seen) as? [Bool] == [true, true] })
    }

    /// One behind a box without any height would only tell its sender that the mail was read.
    @Test func picturesBehindNothingAreNotAskedFor() async throws {
        let mail = try await Shown("""
        <style>#seen, #unseen { background: url(https://images.example.test/cold-start.png) } #unseen { background-image: url(https://images.example.test/edge-cache.png) }</style>
        <div style="background:#ffffff"><div id="seen"><p>Good morning everybody</p></div><div id="unseen"></div></div>
        """, isDark: false, app: app)
        defer { mail.close() }
        mail.mail.showPictures()
        mail.page.showsRemote = true
        mail.view.show(mail.page, of: mail.mail)
        let grounds = "return ['seen', 'unseen'].map((id) => getComputedStyle(document.getElementById(id)).backgroundImage.startsWith('url(\"waft-picture:'))"
        #expect(try await comesTrue { await mail.view.run(grounds) as? [Bool] == [true, false] })
        // It would have been there by now.
        try await Task.sleep(for: .milliseconds(300))
        #expect(await mail.view.run(grounds) as? [Bool] == [true, false])
    }

    /// Nor are those that stand there, until there is something of them to see.
    @Test func picturesNobodySeesAreNotAskedFor() async throws {
        let picture = { (id: String, more: String) in "<img id=\"\(id)\" src=\"https://images.example.test/cold-start.png\" \(more)>" }
        let mail = try await Shown("""
        <style>.top img { width: 100% !important } .shape { height: 0; padding-bottom: 50%; overflow: hidden }</style>
        <div class="top" style="background:#ffffff"><div style="display:none">Hello \(picture("preview", "width=\"0\" height=\"0\""))</div>
        <div style="max-height:0;overflow:hidden">\(picture("closed", ""))</div><div style="opacity:0">\(picture("clear", ""))</div>
        <p>Good morning everybody \(picture("plain", ""))</p><div class="shape">\(picture("shaped", ""))</div>
        <div class="gmail_quote"><blockquote>Good evening \(picture("quoted", ""))</blockquote></div></div>
        <video width="1" height="1" id="film" poster="https://images.example.test/cold-start.png"></video>
        """, isDark: false, app: app)
        defer { mail.close() }
        mail.mail.showPictures()
        mail.page.showsRemote = true
        mail.view.show(mail.page, of: mail.mail)
        let shown = "return [...document.querySelectorAll('img')].filter((one) => one.src.startsWith('waft-picture:')).map((one) => one.id).join(' ')"
        _ = try await comesTrue { await mail.view.run(shown) as? String == "plain shaped" }
        try await Task.sleep(for: .milliseconds(300))
        var found = await mail.view.run(shown) as? String
        #expect(found == "plain shaped")
        await mail.view.run("document.querySelector('.waft-more')?.click()")
        _ = try await comesTrue { await mail.view.run(shown) as? String == "plain shaped quoted" }
        found = await mail.view.run(shown) as? String
        #expect(found == "plain shaped quoted")
    }

    /// The style sheet of a mail may have another picture in place of the one in it, on a page as narrow as that.
    @Test func aPageThatWasTurnedGetsThePictureForItsWidth() async throws {
        let mail = try await Shown("""
        <style>@media (max-width: 600px) { .big { content: url(https://images.example.test/edge-cache.png) } }</style>
        <div style="background:#ffffff"><img class="big" src="https://images.example.test/cold-start.png" width="300"><p>Good morning everybody</p></div>
        """, isDark: false, app: app)
        defer { mail.close() }
        mail.mail.showPictures()
        mail.page.showsRemote = true
        mail.view.show(mail.page, of: mail.mail)
        for (width, name) in [(335.0, "edge-cache"), (740, "cold-start"), (335, "edge-cache")] {
            mail.view.frame.size.width = width
            mail.view.layoutIfNeeded()
            let isThere = "return (({ src, naturalWidth }) => src.startsWith('waft-picture:') && src.includes('\(name)') && naturalWidth > 1)(document.querySelector('.big'))"
            #expect(try await comesTrue { await mail.view.run(isThere) as? Bool == true }, "\(width)")
        }
    }

    /// The styles of a mail may ask for a picture that only tells its sender that the mail was read.
    @Test func trackersInTheStylesOfAMailAreNotAskedFor() async throws {
        let tracker = "https://example.list-manage.com/track/open.php?u=1", picture = "https://images.example.test/cold-start.png"
        let mail = MailBody(.letter("<div style=\"background:url(\(tracker))\"><p>Hello</p></div>"))
        await mail.load(app)
        #expect(await mail.mayLoad(picture) == false, "Not before the reader wants pictures")
        mail.showPictures()
        #expect(await mail.mayLoad(picture))
        #expect(await mail.mayLoad(tracker) == false)
        #expect(await mail.pageBeside().mayLoad(tracker) == false)
    }
}

/// A mail on the screen, as the reader has it there.
@MainActor private final class Shown {
    let mail: MailBody
    let view: MailWebView
    var page = MailPage()
    private let window: UIWindow

    /// Attached to every mail here, by the names it can call them.
    private static let pictures: [AttachmentInfo] = [
        ("paper", drawn { _ in .white }),
        ("sky", drawn { UIColor(white: $0 < 0.5 ? 0.95 : 0.8, alpha: 1) }),
        ("night", drawn { UIColor(white: $0 < 0.5 ? 0.02 : 0.15, alpha: 1) }),
        // Drawn on nothing, the one in black, the other in a dark red and a dark blue.
        ("mark", drawn { Int($0 * 40) % 8 < 3 ? .black : .clear }),
        ("emblem", drawn { Int($0 * 40) % 8 < 3 ? UIColor(red: $0 < 0.3 ? 0.5 : 0.05, green: 0.1, blue: $0 < 0.3 ? 0.1 : 0.35, alpha: 1) : .clear }),
    ].map { name, picture in
        AttachmentInfo(id: name, messageId: "test", filename: "\(name).png", mimeType: "image/png", size: 1, isInline: true, contentId: name, previewDataUrl: picture)
    }

    static let largePhoto = drawn(followedBy: 3 << 20) { UIColor(red: 0.55 + $0 * 0.45, green: 0.85, blue: 1 - $0 * 0.45, alpha: 1) }

    /// A picture of upright stripes, each in the colour for its place from 0 to 1. Bytes that follow
    /// it change nothing but its size.
    private static func drawn(followedBy bytes: Int = 0, _ color: (Double) -> UIColor) -> String {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let picture = UIGraphicsImageRenderer(size: CGSize(width: 40, height: 10), format: format).image { context in
            for x in 0..<40 {
                color(Double(x) / 40).setFill()
                context.fill(CGRect(x: x, y: 0, width: 1, height: 10))
            }
        }
        return "data:image/png;base64,\(((picture.pngData() ?? Data()) + Data(count: bytes)).base64EncodedString())"
    }

    init(_ html: String, isDark: Bool, app: AppModel) async throws {
        var message = MessageDetail.letter(html)
        message.attachments = Self.pictures
        mail = MailBody(message)
        await mail.load(app)
        page.isDark = isDark
        view = try await mail.drawn(page)

        window = UIWindow(windowScene: try #require(UIApplication.shared.connectedScenes.first as? UIWindowScene))
        window.frame = CGRect(x: 0, y: 0, width: view.frame.width, height: max(100, mail.height))
        window.overrideUserInterfaceStyle = isDark ? .dark : .light
        window.backgroundColor = isDark ? UIColor(Color(hex: mail.isSheet ? 0x181818 : 0x121316)) : .white
        view.frame = window.bounds
        window.addSubview(view)
        window.isHidden = false
    }

    func close() { window.isHidden = true }

    func style(of selector: String) async -> String? {
        await view.run("return document.querySelector(selector).getAttribute('style')", ["selector": selector]) as? String
    }

    /// How well what stands in an element can be told from what is painted behind it: from 1, not
    /// at all, to 21, black on white. Pictures come a little later, and so do the colours for them:
    /// this waits for a while, until it is as much as wanted.
    func contrast(of selector: String, waitingFor wanted: Double = 4.5) async throws -> Double {
        var found = 1.0
        for _ in 0..<30 {
            found = try await contrastNow(of: selector)
            if found >= wanted { break }
            try await Task.sleep(for: .milliseconds(50))
        }
        return found
    }

    private func contrastNow(of selector: String) async throws -> Double {
        let box = try #require(await view.run("""
        const element = document.querySelector(selector), range = document.createRange();
        range.selectNodeContents(element);
        const { x, y, width, height } = (element.firstChild ? range : element).getBoundingClientRect();
        return [x, y, width, height];
        """, ["selector": selector]) as? [Double])
        let colors = colors(in: CGRect(x: box[0], y: box[1], width: box[2], height: box[3]).integral)
        guard let ground = colors.max(by: { $0.value < $1.value })?.key else { return 1 }
        // Not the soft edges of the letters.
        return colors.filter { $0.value > 12 }.keys.map { Self.contrast($0, ground) }.max() ?? 1
    }

    /// The colours on the screen there, with how often each is found.
    private func colors(in place: CGRect) -> [[UInt8]: Int] {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 2
        let picture = UIGraphicsImageRenderer(bounds: place, format: format).image { _ in window.drawHierarchy(in: window.bounds, afterScreenUpdates: true) }
        let width = Int(place.width * 2), height = Int(place.height * 2)
        var pixels = [UInt8](repeating: 0, count: width * height * 4)
        guard let image = picture.cgImage, let context = CGContext(
            data: &pixels, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
            space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ) else { return [:] }
        context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        return stride(from: 0, to: pixels.count, by: 4).reduce(into: [:]) { $0[Array(pixels[$1..<$1 + 3]), default: 0] += 1 }
    }

    private static func contrast(_ one: [UInt8], _ other: [UInt8]) -> Double {
        let light = [one, other].map { color in
            let parts = color.map { Double($0) / 255 }.map { $0 <= 0.04045 ? $0 / 12.92 : pow(($0 + 0.055) / 1.055, 2.4) }
            return 0.2126 * parts[0] + 0.7152 * parts[1] + 0.0722 * parts[2] + 0.05
        }
        return max(light[0], light[1]) / min(light[0], light[1])
    }
}
