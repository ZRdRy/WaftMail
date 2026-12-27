import CoreGraphics
import Foundation
import ImageIO
import Testing
import UniformTypeIdentifiers
@testable import Waft

/// Mail that came as text alone.
struct ReaderPlainMailTests {
    @Test func blankLinesDivideParagraphs() {
        #expect(PlainMail.html("Hello Lin,\nsee you.\r\n\r\nMing") == "<div class=\"text\"><p>Hello Lin,<br>see you.</p><p>Ming</p></div>")
    }

    @Test func nothingInItIsHTML() {
        let html = PlainMail.html("<img src=x onerror=alert(1)> & <b>")
        #expect(html == "<div class=\"text\"><p>&lt;img src=x onerror=alert(1)&gt; &amp; &lt;b&gt;</p></div>")
    }

    @Test func theMailItAnswersIsAQuote() throws {
        let html = PlainMail.html("Yes, that works.\n\nOn Monday, 21 December 2026, Ana <ana@example.com>\nwrote:\n> Shall we meet?\n> At ten.")
        let parts = html.components(separatedBy: "<div class=\"text waftmail-quote-block\">")
        #expect(parts.first == "<div class=\"text\"><p>Yes, that works.</p></div>")
        #expect(try #require(parts.last).contains("<blockquote><p>Shall we meet?<br>At ten.</p></blockquote>"))
        #expect(try #require(parts.last).hasPrefix("<p>On Monday"))
    }

    @Test(arguments: ["-----Original Message-----", "---------- Forwarded message ---------", "------------------ 原始邮件 ------------------"])
    func aDividerStartsTheQuote(_ divider: String) {
        let html = PlainMail.html("好的\n\n\(divider)\nFrom: Ana\n\nHi")
        #expect(html.hasPrefix("<div class=\"text\"><p>好的</p></div><div class=\"text waftmail-quote-block\">"))
    }

    @Test func quotedLinesInTheMiddleStayWhereTheyAre() {
        let html = PlainMail.html("> Shall we meet?\nYes.\n> At ten?\nBetter at eleven.")
        #expect(!html.contains("waftmail-quote-block"))
        #expect(html.components(separatedBy: "<blockquote>").count == 3)
    }

    @Test func aMailOfOnlyAQuoteIsNotFoldedAway() {
        #expect(MailContent(plain: "> Shall we meet?\n> At ten.").isAllQuote)
        #expect(!MailContent(plain: "Yes.\n> Shall we meet?").isAllQuote)
    }

    @Test func linesBrokenAtAFixedWidthAreJoined() {
        let text = "The new exhibition opens on Friday, and we would like to show it to you\nbefore everybody else comes to see it.\n\nWarm regards\nAna"
        #expect(PlainMail.html(text).contains("show it to you before everybody"))
        #expect(PlainMail.html(text).contains("Warm regards<br>Ana"))
    }
}

/// Where pictures may come from, and what counts as one.
struct ReaderPictureTests {
    @Test(arguments: [
        "https://images.example.com/a.png",
        "https://images.example.com:8443/a.png?size=2",
    ])
    func addressesAreFetchedAsWritten(_ address: String) throws {
        #expect(RemotePictures.allowed(try #require(URL(string: address)))?.absoluteString == address)
    }

    @Test func fetchedOnlyEncrypted() throws {
        #expect(RemotePictures.allowed(try #require(URL(string: "http://images.example.com/a.png")))?.absoluteString == "https://images.example.com/a.png")
        #expect(RemotePictures.allowed(try #require(URL(string: "http://images.example.com:8080/a.png"))) == nil)
    }

    @Test(arguments: [
        "https://ana:secret@images.example.com/a.png", "https://192.168.1.1/reboot", "https://[fe80::1]/a.png", "https://2130706433/a.png",
        "https://127.0.0.1/a.png", "https://localhost/a.png", "https://printer.local/a.png", "https://nas.home/a.png", "https://router/a.png",
        "https://router./a.png", "https://picture.test/a.png", "file:///etc/hosts", "ftp://images.example.com/a.png", "data:text/html,x",
    ])
    func nothingNearTheReaderIsAsked(_ address: String) throws {
        #expect(RemotePictures.allowed(try #require(URL(string: address))) == nil)
    }

    @Test func onlyPicturesReachThePage() async throws {
        #expect(await Picture.read(Data("<html><script>1</script></html>".utf8)) == nil)
        #expect(await Picture.read(Data("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"9\" height=\"9\"/>".utf8)) == nil)
        #expect(await Picture.read(Data()) == nil)
        let small = try #require(await Picture.read(try picture(width: 40, height: 30)))
        #expect(small.type == "image/png")
    }

    @Test func aHugePictureIsMadeSmaller() async throws {
        let read = try #require(await Picture.read(try picture(width: 6000, height: 3000)))
        let source = try #require(CGImageSourceCreateWithData(read.data as CFData, nil))
        let size = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any]
        #expect(size?[kCGImagePropertyPixelWidth] as? Int == 2400)
    }

    @Test func dataAddressesHoldPixels() {
        #expect(MailContent.data(of: "data:image/png;base64,aGVsbG8=") == Data("hello".utf8))
        #expect(MailContent.data(of: "data:image/svg+xml;base64,aGVsbG8=") == nil)
        #expect(MailContent.data(of: "data:text/html;base64,aGVsbG8=") == nil)
    }

    @Test func attachedPicturesAreFoundByAnyWritingOfTheirName() {
        #expect(MailContent.pictureName("<Logo%201@Example.com>") == "logo 1@example.com")
        let mail = PreparedMail(html: "<img src=\"cid:logo%201@example.com\"><td style=\"background:url('cid:Back')\">", remoteImages: 0, trackers: 0)
        #expect(MailContent(mail, text: "", previews: [:]).pictures == ["logo 1@example.com", "back"])
    }

    private func picture(width: Int, height: Int) throws -> Data {
        let context = try #require(CGContext(
            data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue
        ))
        let written = NSMutableData()
        let target = try #require(CGImageDestinationCreateWithData(written, UTType.png.identifier as CFString, 1, nil))
        CGImageDestinationAddImage(target, try #require(context.makeImage()), nil)
        #expect(CGImageDestinationFinalize(target))
        return written as Data
    }
}

@MainActor struct ReaderLinkTests {
    @Test func aMailAddressFillsInALetter() throws {
        let url = try #require(URL(string: "mailto:ana@example.com,%20ben@example.com?Subject=Hi%20there&body=One%0D%0ATwo&to=cy@example.com"))
        let letter = try #require(MailLinks.Letter(url))
        #expect(letter.people == ["ana@example.com", "ben@example.com", "cy@example.com"])
        #expect(letter.subject == "Hi there")
        #expect(letter.text == "One\nTwo")
    }

    @Test func whatTheReaderWouldNotSeeIsLeftOut() throws {
        let url = try #require(URL(string: "mailto:ana@example.com?attach=/etc/passwd&bcc=spy@example.net&cc=spy@example.net"))
        let letter = try #require(MailLinks.Letter(url))
        #expect(letter.people == ["ana@example.com"])
        #expect(letter.subject.isEmpty && letter.text.isEmpty)
        #expect(MailLinks.Letter(try #require(URL(string: "https://example.com"))) == nil)
    }
}

struct ReaderLanguageTests {
    @Test func theLanguageOfAText() {
        #expect(Languages.of("We noticed a new sign-in to your account from a computer in Lisbon.") == "en")
        #expect(Languages.of("周五评审的材料我放在附件里了，麻烦你抽空看一下。") == "zh-Hans")
        #expect(Languages.of("") == nil)
    }

    @Test func oneLanguageUnderSeveralCodes() {
        #expect(Languages.isSame("zh-Hans", "zh-CN"))
        #expect(Languages.isSame("en-GB", "en"))
        #expect(!Languages.isSame("en", "zh-CN"))
    }
}
