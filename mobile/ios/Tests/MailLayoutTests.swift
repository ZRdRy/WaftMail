import Testing
import UIKit
import WebKit
@testable import Waft

/// How mail made for a desk is laid out on a phone: nothing cut off, on something else, or in pieces, and all
/// of it as large as it can be read. The mails are made up, each built like one that went wrong once.
@MainActor @Suite(.serialized) struct MailLayoutTests {
    let app = AppModel.shared

    init() async throws {
        let end = Date.now.addingTimeInterval(20)
        while Date.now < end {
            if case .ready = app.phase { return }
            try await Task.sleep(for: .milliseconds(50))
        }
        Issue.record("The fictional mailbox did not open")
    }

    // MARK: Looking at a page

    private func opened(_ html: String, width: CGFloat = 402, page: MailPage = MailPage()) async throws -> (mail: MailBody, view: MailWebView) {
        let mail = MailBody(.letter(html))
        await mail.load(app)
        let view = try await mail.drawn(page, width: width)
        // It is laid out once more when its pictures are there.
        await view.waitForPictures()
        try await Task.sleep(for: .milliseconds(120))
        return (mail, view)
    }

    private func boxes(_ selector: String, in view: MailWebView) async -> [CGRect] {
        let found = await view.run("""
        return [...document.querySelectorAll(selector)].map((one) => { const { x, y, width, height } = one.getBoundingClientRect(); return [x, y, width, height]; })
        """, ["selector": selector]) as? [[Double]] ?? []
        return found.map { CGRect(x: $0[0], y: $0[1], width: $0[2], height: $0[3]) }
    }

    /// The lines in which the words of each element stand, as they read.
    private func lines(_ selector: String, in view: MailWebView) async -> [[String]] {
        await view.run("""
        return [...document.querySelectorAll(selector)].map((one) => {
          const [range, walker, lines] = [document.createRange(), document.createTreeWalker(one, NodeFilter.SHOW_TEXT), []];
          let bottom = -Infinity;
          while (walker.nextNode()) for (let n = 0; n < walker.currentNode.length; n += 1) {
            range.setStart(walker.currentNode, n);
            range.setEnd(walker.currentNode, n + 1);
            const box = range.getBoundingClientRect();
            if (!box.width || !walker.currentNode.data[n].trim()) continue;
            if ((box.top + box.bottom) / 2 > bottom) lines.push("");
            bottom = Math.max(box.bottom, lines.at(-1) ? bottom : -Infinity);
            lines[lines.length - 1] += walker.currentNode.data[n];
          }
          return lines;
        })
        """, ["selector": selector]) as? [[String]] ?? []
    }

    /// Where the words of an element are, without the room around them.
    private func words(_ selector: String, in view: MailWebView) async -> [CGRect] {
        let found = await view.run("""
        return [...document.querySelectorAll(selector)].map((one) => {
          const [range, walker] = [document.createRange(), document.createTreeWalker(one, NodeFilter.SHOW_TEXT)];
          let [left, top, right, bottom] = [Infinity, Infinity, -Infinity, -Infinity];
          while (walker.nextNode()) {
            if (!walker.currentNode.data.trim()) continue;
            range.selectNodeContents(walker.currentNode);
            for (const box of range.getClientRects()) [left, top, right, bottom] = [Math.min(left, box.left), Math.min(top, box.top), Math.max(right, box.right), Math.max(bottom, box.bottom)];
          }
          return [left, top, right - left, bottom - top];
        })
        """, ["selector": selector]) as? [[Double]] ?? []
        return found.map { CGRect(x: $0[0], y: $0[1], width: $0[2], height: $0[3]) }
    }

    private func number(_ script: String, in view: MailWebView) async -> Double { await view.run("return \(script)") as? Double ?? .nan }

    /// How large an element is drawn, with all that it stands in.
    private func scale(_ selector: String, in view: MailWebView) async -> Double {
        await number("""
        (() => { let scale = 1; for (let one = document.querySelector("\(selector)"); one; one = one.parentElement) scale *= parseFloat(getComputedStyle(one).zoom) || 1; return scale; })()
        """, in: view)
    }

    /// Nothing of the page is beside the screen, and none of it has to be moved to be read.
    private func expectThatItFits(_ view: MailWebView, at place: SourceLocation = #_sourceLocation) async {
        #expect(await view.run("return document.documentElement.scrollWidth <= document.documentElement.clientWidth") as? Bool == true, sourceLocation: place)
        #expect(await view.run("return !document.querySelector('.waft-wide') && [...document.querySelectorAll('.waft-table')].every((one) => one.scrollWidth <= one.clientWidth + 1)") as? Bool == true, sourceLocation: place)
    }

    /// With a mark on it: one in a single colour would be a pattern, on which words may stand anywhere.
    private func picture(_ width: Int, _ height: Int, _ colour: String = "#c03030") -> String {
        let mark = "<rect width='22%' height='100%' fill='#5a1010'/>"
        let drawing = "<svg xmlns='http://www.w3.org/2000/svg' width='\(width)' height='\(height)'><rect width='100%' height='100%' fill='\(colour)'/>\(mark)</svg>"
        return "data:image/svg+xml;base64," + Data(drawing.utf8).base64EncodedString()
    }

    private func row(_ cells: [String], _ tag: String = "td", _ attributes: String = "") -> String {
        "<tr>" + cells.map { "<\(tag) \(attributes)>\($0)</\(tag)>" }.joined() + "</tr>"
    }

    private static let sentence = "The exhibition in the old customs house opens on Friday, and everyone who helped is invited. "

    // MARK: What the mail says about its looks

    /// Many mails have their looks in the head, not at each element.
    @Test func theStylesInTheHeadCount() async throws {
        let (mail, view) = try await opened("""
        <html><head><style>.page{background:#b3261e;padding:20px} .title{font-size:26px;color:#ffffff} .card{background:#ffffff;border-radius:12px;padding:12px}</style></head>
        <body><div class="page"><div class="title">Your statement</div><div class="card">\(Self.sentence)</div></div></body></html>
        """)
        #expect(mail.isSheet)
        #expect(await view.run("return getComputedStyle(document.querySelector('.page')).backgroundColor") as? String == "rgb(179, 38, 30)")
        #expect(await view.run("return getComputedStyle(document.querySelector('.title')).color") as? String == "rgb(255, 255, 255)")
        #expect(await number("parseFloat(getComputedStyle(document.querySelector('.title')).fontSize)", in: view) == 26)
        #expect(await number("parseFloat(getComputedStyle(document.querySelector('.card')).borderTopLeftRadius)", in: view) == 12)
    }

    /// Those of the mail are for the mail only.
    @Test func theStylesOfAMailDoNotReachOurOwnButton() async throws {
        let (_, view) = try await opened("""
        <html><head><style>button{display:none!important} *{color:#ffffff} div{position:fixed;top:0}</style></head>
        <body><p>Yes.</p><blockquote type="cite"><p>Shall we meet?</p></blockquote></body></html>
        """)
        let button = try #require(await boxes(".waft-more", in: view).first)
        #expect(button.width > 20 && button.height > 10, "\(button)")
    }

    /// Nor may it call its own parts by the names of ours, or hide what tells that there is more to read.
    @Test(arguments: [".waft-more", "[class]", "[class^='waft']", "#mail .waft-more.waft-more"]) func aMailCannotHideOurOwnButton(selector: String) async throws {
        let (_, view) = try await opened("""
        <html><head><style>\(selector){display:none!important;visibility:hidden!important;opacity:0!important;width:0!important;height:0!important;font-size:0!important;position:absolute!important;left:-999px!important}</style></head>
        <body><p>Yes.</p><blockquote type="cite"><p>Shall we meet?</p></blockquote></body></html>
        """)
        let button = try #require(await boxes(".waft-more", in: view).first)
        #expect(button.width > 20 && button.height > 10 && button.minX >= 0, "\(button)")
        #expect(await view.run("const { visibility, opacity } = getComputedStyle(document.querySelector('.waft-more')); return [visibility, opacity]") as? [String] == ["visible", "1"])
    }

    /// However a rule of a mail is written, it ends where the mail does.
    @Test(arguments: [
        ".beside", "a\\,.beside", ".x\\, .beside", "html ~ .beside", ":root + .beside", "body ~ .beside", "body + .beside", ":is(html, body) ~ .beside", "[title='a\\',b'], .beside",
        ".a:not([x=',']) , .beside", "body:has(p) ~ .beside", "#mail ~ .beside", "*|* ~ .beside", ":is(.a, .beside", "div:nth-child(2n of p, .beside)",
    ]) func theRulesOfAMailEndWhereItDoes(selector: String) async throws {
        let (_, view) = try await opened("<html><head><style>\(selector){color:#010203!important;--beside:1}</style></head><body><p>Hello</p></body></html>")
        let colour = await view.run("""
        const beside = document.createElement("p");
        beside.className = "beside";
        document.body.append(beside);
        return getComputedStyle(beside).color;
        """) as? String
        #expect(colour != nil && colour != "rgb(1, 2, 3)")
    }

    /// Something was left open at the end of a sheet. All that comes after it would be part of that.
    @Test(arguments: [".a{--x:url(", ".a{--x:'", ".a{--x:[(", ".a{color:red}/*", "@media all{.a{color:red", ".a{background:url(b"]) func aSheetThatNeverEndsTakesInNoOther(sheet: String) async throws {
        let (_, view) = try await opened("<html><head><style>\(sheet)</style><style>.words{color:#123456}</style></head><body><p class='words'>Hello</p><p class='a'>Hello</p></body></html>")
        #expect(await view.run("return getComputedStyle(document.querySelector('.words')).color") as? String == "rgb(18, 52, 86)")
    }

    @Test func aPictureForPhonesTakesThePlaceOfTheOther() async throws {
        let (_, view) = try await opened("""
        <html><head><style>@media (max-width:600px){ .swap{content:url("\(picture(300, 400, "#3060c0"))");width:300px!important;height:auto!important} }</style></head>
        <body><table width="600" bgcolor="#ffffff"><tr><td><img class="swap" width="600" height="200" src="\(picture(600, 200))"></td></tr></table></body></html>
        """)
        let shown = try #require(await boxes(".swap", in: view).first)
        #expect(abs(shown.height / shown.width - 400.0 / 300) < 0.03, "\(shown)")
        #expect(await number("document.querySelector('.swap').naturalHeight", in: view) == 400)
    }

    /// One that only a phone shows has no size of its own, so that no other program shows it.
    @Test func aPictureOnlyForPhonesIsShown() async throws {
        let (_, view) = try await opened("""
        <html><head><style>@media (max-width:600px){ .desk{display:none!important} .phone{display:block!important;width:100%!important;height:auto!important} }</style></head>
        <body><table width="600" bgcolor="#ffffff"><tr><td><img class="desk" width="600" height="200" src="\(picture(600, 200))">\
        <img class="phone" width="0" height="0" style="display:none" src="\(picture(300, 200, "#3060c0"))"></td></tr></table></body></html>
        """)
        let shown = try #require(await boxes(".phone", in: view).first)
        #expect(shown.width > 360 && abs(shown.width / shown.height - 1.5) < 0.03, "\(shown)")
        #expect(await boxes(".desk", in: view).first?.width == 0)
    }

    @Test func wordsThatOnlyAppearLaterAreThere() async throws {
        let (_, view) = try await opened("""
        <html><head><style>@keyframes come{from{opacity:0}to{opacity:1}} .late{opacity:0;animation:come 1s 60s forwards}</style></head><body><p class="late">Hello</p></body></html>
        """)
        #expect(try await comesTrue { await number("parseFloat(getComputedStyle(document.querySelector('.late')).opacity)", in: view) == 1 })
    }

    @Test func aFilmIsThePictureItBeginsWith() async throws {
        let (_, view) = try await opened("""
        <table width="600" bgcolor="#ffffff"><tr><td><video width="600" height="300" poster="https://images.example.com/film.png"><source src="https://example.com/a.mp4"></video></td></tr></table>
        """)
        #expect(await view.run("return !document.querySelector('video')") as? Bool == true)
        #expect(await boxes("#mail img", in: view).first.map { $0.width > 300 && abs($0.width / $0.height - 2) < 0.1 } == true)
    }

    /// In a page of the newer kind, each picture in a cell has the room for a line of text below it.
    @Test(arguments: [("<!DOCTYPE html>", true), ("", false)])
    func aMailIsAPageOfTheKindItSays(kind: String, isStandard: Bool) async throws {
        let (_, view) = try await opened("\(kind)<html><body><table bgcolor=\"#ffffff\"><tr><td>\(Self.sentence)</td></tr></table></body></html>")
        #expect(await view.run("return document.doctype.publicId === ''") as? Bool == isStandard)
    }

    // MARK: Words on pictures

    /// A statement: its headings are drawn, and the words of them stand on the drawing.
    private var statement: String {
        """
        <html><head><style>
        .page{width:750px;margin:0 auto;background:#e2584d} .title{width:690px;height:98px;margin:0 auto;font-size:32px;line-height:98px;text-align:center;color:#c03030}
        .card{width:690px;margin:0 auto;background:#ffffff} .sum{font-size:30px;font-weight:bold;word-break:break-all}
        </style></head><body><div class="page"><img width="750" height="280" src="\(picture(750, 280))">
        <div class="title" style="background:url(\(picture(690, 98, "#fff0ee"))) no-repeat"><span>额度和积分</span></div>
        <table class="card" cellpadding="0" cellspacing="0"><tr><td width="50%" align="center">可用额度 <span class="sum">￥28,640.15</span></td><td width="50%" align="center">积分余额 <span class="sum">614</span></td></tr></table>
        <div class="title" style="background:url(\(picture(690, 98, "#fff0ee"))) no-repeat"><span>消费明细</span></div></div></body></html>
        """
    }

    @Test(arguments: [320.0, 402, 430]) func wordsStayOnThePictureBehindThem(width: Double) async throws {
        let (mail, view) = try await opened(statement, width: width)
        #expect(mail.isSheet)
        await expectThatItFits(view)
        let titles = await boxes(".title", in: view), written = await words(".title span", in: view)
        #expect(titles.count == 2 && written.count == 2)
        for (title, words) in zip(titles, written) {
            #expect(abs(title.width / title.height - 690.0 / 98) < 0.4, "The drawing keeps its shape: \(title)")
            #expect(title.width > width * 0.9, "It is as wide as the rest of the page: \(title)")
            #expect(abs(words.midX - title.midX) < 3 && abs(words.midY - title.midY) < 4 && words.minX > title.minX && words.maxX < title.maxX, "\(words) on \(title)")
        }
        #expect(await lines(".sum", in: view) == [["￥28,640.15"], ["614"]])
    }

    /// How large the drawing is, stands beside it in points.
    @Test func wordsStayOnADrawingOfAWrittenSize() async throws {
        let (_, view) = try await opened("""
        <table width="640" cellpadding="0" cellspacing="0"><tr><td class="card" width="640" height="900" valign="top" style="background-image:url(\(picture(1280, 1800, "#c8f0e8")));background-repeat:no-repeat;background-size:640px 900px">
        <div style="width:640px;height:900px"><div style="padding-top:600px;text-align:center;font-size:24px"><span class="line">您的新年红包</span></div></div></td></tr></table>
        """)
        let card = try #require(await boxes(".card", in: view).first), line = try #require(await words(".line", in: view).first)
        #expect(card.width > 390 && abs(card.height / card.width - 900.0 / 640) < 0.03, "\(card)")
        #expect(abs((line.midY - card.minY) / card.height - 0.68) < 0.03, "\(line) on \(card)")
        await expectThatItFits(view)
    }

    /// A page of older mail put together from pieces. Between two of them, no line of the page may shine through.
    @Test func thePiecesOfAPictureStayTogether() async throws {
        let pieces = [320, 180, 260].map { "<tr><td><img border=\"0\" style=\"display:block\" width=\"750\" height=\"\($0)\" src=\"\(picture(750, $0))\"></td></tr>" }.joined()
        let (_, view) = try await opened("""
        <table width="750" cellpadding="0" cellspacing="0" border="0">\(pieces)<tr><td><table width="750" cellpadding="0" cellspacing="0" border="0"><tr>
        <td><img style="display:block" width="375" height="180" src="\(picture(375, 180))"></td><td><img style="display:block" width="375" height="180" src="\(picture(375, 180))"></td></tr></table></td></tr></table>
        """)
        let found = await boxes("#mail img", in: view)
        #expect(found.count == 5)
        for (above, below) in zip(found, found.dropFirst()).prefix(3) { #expect(abs(below.minY - above.maxY) < 0.7, "\(above) \(below)") }
        #expect(abs(found[4].minX - found[3].maxX) < 0.7 && abs(found[4].minY - found[3].minY) < 0.7)
        #expect(found.allSatisfy { $0.maxX <= 403 })
    }

    /// The ground of a page may be drawn in parts, each in a table of its own. Drawn smaller, one ended a hair
    /// before the next, and a light line went through all of them.
    @Test(arguments: [360.0, 375, 393, 402, 412, 430]) func thePartsOfAGroundTouch(width: Double) async throws {
        let parts = [[57.2, 31.3, 75.3], [59.0, 27.7, 24.7, 70.9, 38.5], [34.7, 64.2, 54.3], [46.2, 72.2, 37.0, 32.5, 75.8], [65.5, 61.6, 27.6, 66.5, 57.1], [67.7, 70.1, 39.1, 57.3]].enumerated().map { n, heights in
            let height = heights.reduce(0, +), rows = heights.map { "<tr style='height:\($0)px'><td align='center' style='height:\($0)px;font-size:19px;color:#ffffff'>您的消费明细如下</td></tr>" }.joined()
            let part = "<table class='part' width='660' height='\(height)px' cellpadding='0' cellspacing='0' style=\"background:url(\(picture(660, Int(height)))) no-repeat\">\(rows)</table>"
            return n % 2 == 0 ? part : "<table width='660' cellpadding='0' cellspacing='0'><tr style='height:\(height)px'><td style='height:\(height)px'>\(part)</td></tr></table>"
        }.joined()
        let (_, view) = try await opened(parts, width: width)
        let found = await boxes(".part", in: view)
        #expect(found.count == 6 && found.allSatisfy { $0.width > width - 2 })
        for (above, below) in zip(found, found.dropFirst()) { #expect(below.minY <= above.maxY && below.minY > above.maxY - 1, "\(below.minY - above.maxY)") }
    }

    /// Words on a drawing get larger where they have room, but not up to the edge of what is drawn there.
    @Test(arguments: [320.0, 360, 402]) func smallWordsOnADrawingGrowAsFarAsTheyHaveRoom(width: Double) async throws {
        let (_, view) = try await opened("""
        <table class="card" width="660" height="260" cellpadding="0" cellspacing="0" style="background:url(\(picture(660, 260, "#fff0ee"))) no-repeat"><tr style="height:130px"><td width="32"></td><td width="596">
        <div style="font-size:19px"><span class="line">各位住户，本月的水电用量已经抄好，每家的费用和余额列在下面：</span></div></td><td width="32"></td></tr>
        <tr style="height:130px"><td></td><td><div class="note" style="font-size:12px"><span>09:41:05</span></div></td><td></td></tr></table>
        """, width: width)
        let card = try #require(await boxes(".card", in: view).first), line = try #require(await words(".line", in: view).first)
        let share = card.width / 660
        #expect(line.maxX <= card.maxX - 44 * share && line.height < 19 * 1.8 * share, "\(line) in \(card)")
        let size = await number("parseFloat(getComputedStyle(document.querySelector('.note span')).fontSize)", in: view) * share
        #expect(size > 12 * share * 1.3, "\(size) instead of \(12 * share)")
    }

    // MARK: What stands beside each other

    @Test func aMailMadeForPhonesIsLeftAlone() async throws {
        let (_, view) = try await opened("""
        <html><head><style>@media (max-width:600px){ .col{display:block!important;width:auto!important} }</style></head><body>
        <table width="100%" style="max-width:600px" bgcolor="#ffffff" cellpadding="0" cellspacing="0"><tr><td class="col" width="50%" style="padding:16px;font-size:15px">\(Self.sentence)</td>
        <td class="col" width="50%" style="padding:16px;font-size:15px">\(Self.sentence)</td></tr></table></body></html>
        """)
        let columns = await boxes(".col", in: view)
        #expect(columns.count == 2 && columns.allSatisfy { $0.width > 380 } && columns[1].minY >= columns[0].maxY - 1, "\(columns)")
        #expect(await view.run("return [...document.querySelectorAll('#mail, #mail *')].every((one) => !one.style.zoom && !one.style.getPropertyPriority('font-size'))") as? Bool == true)
    }

    @Test(arguments: ["table", "flex", "grid"]) func columnsOfTextStandBelowEachOther(kind: String) async throws {
        let part = { (style: String) in "<div class='part' style='\(style)'>\(String(repeating: Self.sentence, count: 3))</div>" }
        let html = switch kind {
        case "table": "<table width='640' bgcolor='#ffffff'><tr>\(String(repeating: "<td width='33%' valign='top'>\(part(""))</td>", count: 3))</tr></table>"
        case "flex": "<div style='width:640px;background:#f4f4f4;display:flex;gap:20px'>\(String(repeating: part("flex:1"), count: 3))</div>"
        default: "<div style='width:640px;background:#f4f4f4;display:grid;grid-template-columns:repeat(3,1fr);gap:20px'>\(String(repeating: part(""), count: 3))</div>"
        }
        let (_, view) = try await opened(html)
        let parts = await boxes(".part", in: view)
        #expect(parts.count == 3 && parts.allSatisfy { $0.width > 300 } && zip(parts, parts.dropFirst()).allSatisfy { $1.minY >= $0.maxY - 1 }, "\(parts)")
        await expectThatItFits(view)
    }

    /// The words would have the room of a few signs, while the button beside them has more than it needs.
    @Test func wordsBetweenAFaceAndAButtonGetTheirOwnLines() async throws {
        let (_, view) = try await opened("""
        <table width="620" bgcolor="#ffffff"><tr><td style="padding:24px"><table width="572" cellpadding="16"><tr><td width="72" valign="top"><img class="face" width="72" height="72" src="\(picture(72, 72))"></td>
        <td class="words" valign="top">陈一诺　5年经验 · 本科 · 28岁<br>应聘职位：高级前端开发工程师（上海）　期望薪资：30-45K·15薪<br>熟悉性能优化、工程化与数据可视化，带过六人的小组。</td>
        <td width="110" align="center"><a class="button" style="display:block;background:#00bebd;color:#fff;line-height:36px">查看简历</a></td></tr></table></td></tr></table>
        """)
        #expect(await boxes(".words", in: view).first.map { $0.width > 250 } == true)
        #expect(await lines(".button", in: view) == [["查看简历"]])
        #expect(await boxes(".face", in: view).first.map { $0.width == 72 && $0.height == 72 } == true)
    }

    @Test func aFaceStaysBesideItsWords() async throws {
        let (_, view) = try await opened("""
        <table width="600" bgcolor="#ffffff"><tr><td width="56"><img class="face" width="40" height="40" src="\(picture(40, 40))"></td><td class="words">\(Self.sentence)</td><td class="date" width="110" align="right">2026-12-28</td></tr></table>
        """)
        let face = try #require(await boxes(".face", in: view).first), beside = try #require(await words(".words", in: view).first)
        #expect(face.width > 36 && face.maxX + 4 <= beside.minX && beside.width > 150, "\(face) \(beside)")
        #expect(await lines(".date", in: view) == [["2026-12-28"]])
    }

    @Test func aPictureGetsItsOwnLinesWhereItLeavesNoRoom() async throws {
        let (_, view) = try await opened("""
        <table width="700" bgcolor="#ffffff"><tr><td style="padding:16px;font-size:15px"><img align="left" width="280" height="190" src="\(picture(280, 190))"><span class="words">\(String(repeating: Self.sentence, count: 4))</span></td></tr></table>
        """)
        let shown = try #require(await boxes("#mail img", in: view).first), beside = try #require(await words(".words", in: view).first)
        #expect(beside.minY >= shown.maxY - 6 && shown.maxX <= 402, "\(shown) \(beside)")
    }

    /// The words below a picture belong to it. Those beside it stood in pieces of a few letters.
    @Test func aPictureWithACaptionGetsItsOwnLinesToo() async throws {
        let (_, view) = try await opened("""
        <table width="600" bgcolor="#ffffff"><tr><td style="padding:20px;font-size:16px">
        <figure class="large" style="float:right;width:300px;margin:0 0 10px 16px"><img src="\(picture(300, 200))" width="300"><figcaption>The customs house in 1911</figcaption></figure>
        <p class="first">\(Self.sentence)</p><p>\(Self.sentence)</p>
        <figure class="small" style="float:left;width:120px;margin:0 16px 10px 0"><img src="\(picture(120, 120))" width="120"><figcaption>Poster</figcaption></figure>
        <p class="second">\(Self.sentence)</p></td></tr></table>
        """)
        let large = try #require(await boxes(".large", in: view).first), small = try #require(await boxes(".small", in: view).first)
        let first = try #require(await words(".first", in: view).first), second = try #require(await words(".second", in: view).first)
        #expect(first.minY >= large.maxY - 1 && first.width > 250, "\(first) below \(large)")
        #expect(second.minX > small.maxX && second.minY < small.maxY, "\(second) beside \(small)")
    }

    @Test func buttonsStayInOneRowWithTheirWordsWhole() async throws {
        let buttons = ["同意", "驳回", "转交他人处理", "查看详情"].map { "<td style='padding-right:12px'><a class='button' style='display:inline-block;padding:10px 24px;background:#409eff;color:#fff;font-size:14px'>\($0)</a></td>" }.joined()
        let (_, view) = try await opened("<table width='640' bgcolor='#ffffff'><tr><td>您有一条新的审批，请尽快处理。</td></tr><tr><td><table><tr>\(buttons)</tr></table></td></tr></table>")
        #expect(await lines(".button", in: view) == [["同意"], ["驳回"], ["转交他人处理"], ["查看详情"]])
        let found = await boxes(".button", in: view)
        #expect(found.allSatisfy { abs($0.midY - found[0].midY) < 2 && $0.maxX <= 402 })
        #expect(zip(found, found.dropFirst()).allSatisfy { $1.minX - $0.maxX >= 4 }, "\(found)")
    }

    /// Its cell says how wide it is, and nothing around it does.
    @Test func aButtonIsAsWideAsItWasDesigned() async throws {
        let button = "<table align='center' cellpadding='0' cellspacing='0'><tr><td class='button' width='180' height='44' align='center' bgcolor='#1a6cff' style='border-radius:22px'><a style='color:#ffffff;font-size:16px'>立即查看新品</a></td></tr></table>"
        let (_, view) = try await opened("<table width='600' bgcolor='#ffffff'><tr><td style='padding:20px'><p>\(Self.sentence)</p>\(button)</td></tr></table>")
        let shown = try #require(await boxes(".button", in: view).first), words = try #require(await words(".button", in: view).first)
        #expect(abs(shown.width - 180) < 2 && abs(shown.midX - 201) < 3, "\(shown)")
        #expect(words.minX >= shown.minX + 30 && words.maxX <= shown.maxX - 30, "\(words) on \(shown)")
    }

    /// The table around it is only as wide as what is in it.
    @Test func aButtonKeepsItsWidthInATableOfNone() async throws {
        let button = "<table style='width:340px' cellpadding='0' cellspacing='0'><tr><td class='button' align='center' style='background:#000000;padding:12px 0'><a style='color:#ffffff;font-size:16px;white-space:nowrap'>立即选购</a></td></tr></table>"
        let (_, view) = try await opened("<table width='600' bgcolor='#ffffff'><tr><td align='center' style='padding:20px'><p>\(Self.sentence)</p><table cellpadding='0' cellspacing='0'><tr><td align='center'>\(button)</td></tr></table></td></tr></table>")
        let shown = try #require(await boxes(".button", in: view).first)
        #expect(shown.width > 320 && abs(shown.midX - 201) < 3, "\(shown)")
        await expectThatItFits(view)
    }

    /// The columns beside it are empty, and its words stood below each other in what was left to it.
    @Test func aButtonGetsTheRoomOfEmptyColumns() async throws {
        let (_, view) = try await opened("""
        <table width="600" bgcolor="#6e6aff" cellpadding="0" cellspacing="0"><tr><td width="33%"> </td><td width="10%">&nbsp;</td><td width="33%" align="right"><table cellpadding="0" cellspacing="0"><tr><td bgcolor="#feffef" style="border-radius:100px"><a class="button" style="display:block;padding:12px 24px;font-size:16px;line-height:18px;font-weight:700">Take the product tour</a></td></tr></table></td></tr>
        <tr><td colspan="3" style="padding:20px;color:#ffffff">\(Self.sentence)</td></tr></table>
        """)
        #expect(await lines(".button", in: view) == [["Taketheproducttour"]])
        await expectThatItFits(view)
    }

    /// Cells without a width only keep a page in the middle of a wider one. Here they took as much of it as there.
    @Test func whatStoodInTheMiddleGetsTheWholePage() async throws {
        let gap = "<td><img src='\(picture(10, 1))' width='10' height='1' style='display:block'></td>"
        let menu = row(["View the shop", "Read our letters", "Ask the neighbours"].map { "<span class='item' style='font-size:12px'>\($0)</span>" })
        let (_, view) = try await opened("""
        <table width="980" bgcolor="#ffffff" cellpadding="0" cellspacing="0"><tr><td style="padding:20px">\(Self.sentence)</td></tr>
        <tr><td><table width="100%" cellpadding="0" cellspacing="0"><tr>\(gap)<td class="middle" width="580"><table width="100%" cellpadding="0" cellspacing="0">\(menu)</table></td>\(gap)</tr></table></td></tr></table>
        """)
        #expect(await boxes(".middle", in: view).first.map { $0.width > 360 } == true)
        #expect(await lines(".item", in: view).allSatisfy { $0.count == 1 })
    }

    /// The table they are in is drawn smaller for its words. They were so once more, and filled only a part of it.
    @Test func picturesInATableThatIsDrawnSmallerFillIt() async throws {
        let halves = row(["#308030", "#3030c0"].map { "<img class='half' width='285' src='\(picture(285, 120, $0))' style='display:block'>" }, "td", "width='285'")
        let words = row(["Home cleaning", "Handyman work", "Furniture assembly", "Garden and yard"], "td", "width='142' align='center' nowrap style='font-size:14px;font-weight:bold'")
        let (_, view) = try await opened("""
        <table class="page" width="570" bgcolor="#ffffff" cellpadding="0" cellspacing="0"><tr><td colspan="4"><table width="570" cellpadding="0" cellspacing="0">\(halves)</table></td></tr>\(words)\(words)
        <tr><td colspan="4" style="padding:15px">\(String(repeating: Self.sentence, count: 3))</td></tr></table>
        """)
        let halvesHere = await boxes(".half", in: view), page = try #require(await boxes(".page", in: view).first)
        #expect(halvesHere.count == 2 && abs(halvesHere[0].minX - page.minX) < 3 && abs(halvesHere[1].maxX - page.maxX) < 3, "\(halvesHere) \(page)")
        #expect(await number("parseFloat(document.querySelector('.page').style.zoom) || 1", in: view) < 1)
    }

    /// In a narrow column it cannot be.
    @Test func theWordsOfAButtonDoNotTouchItsEdge() async throws {
        let offer = "<td width='200' align='center' valign='top'><p>基础版</p><a class='button' style='display:inline-block;width:130px;line-height:36px;background:#1a6cff;color:#ffffff;font-size:14px'>选择这一版</a></td>"
        let (_, view) = try await opened("<table width='600' bgcolor='#ffffff'><tr>\(offer)\(offer)\(offer)</tr></table>", width: 320)
        #expect(await lines(".button", in: view) == Array(repeating: ["选择这一版"], count: 3))
        let shown = await boxes(".button", in: view), words = await words(".button", in: view)
        #expect(shown.count == 3 && zip(shown, words).allSatisfy { $1.minX >= $0.minX + 4 && $1.maxX <= $0.maxX - 4 }, "\(words) on \(shown)")
        await expectThatItFits(view)
    }

    @Test func figuresOfTwoColumnsStandApart() async throws {
        let figures = ["¥1,128,456", "1,023,891", "14.86%", "¥1,110.62"].map { "<td width='25%' align='center'><div class='figure' style='font-size:24px;font-weight:bold'>\($0)</div><div style='font-size:12px'>较上周</div></td>" }.joined()
        let (_, view) = try await opened("<table width='640' bgcolor='#ffffff'><tr>\(figures)</tr></table>")
        #expect(await lines(".figure", in: view).allSatisfy { $0.count == 1 })
        let found = await words(".figure", in: view)
        #expect(found.count == 4 && zip(found, found.dropFirst()).allSatisfy { $1.minX - $0.maxX >= 3 }, "\(found)")
    }

    /// The other rows of their table may have columns as well. Those would hold them to the width of the first.
    @Test func whatStandsBelowEachOtherHasAllOfThePage() async throws {
        let long = String(repeating: Self.sentence, count: 4)
        let (_, view) = try await opened("""
        <table width="745" bgcolor="#ffffff"><tr><td width="166" valign="top"><p class="part">\(long)</p></td><td valign="top"><p class="part">\(long)</p></td></tr>
        <tr><td></td><td><p class="part">\(long)</p></td></tr></table>
        """)
        let parts = await boxes(".part", in: view)
        #expect(parts.count == 3 && parts.allSatisfy { $0.width > 340 }, "\(parts)")
        for (above, below) in zip(parts, parts.dropFirst()) { #expect(below.minY >= above.maxY, "\(above) \(below)") }
        await expectThatItFits(view)
    }

    /// Boxes go to the next line by themselves, and would be as narrow there as they were beside each other.
    @Test func aBoxThatIsAloneInItsLineHasAllOfIt() async throws {
        let part = "<div class='part' style='display:inline-block;vertical-align:top;width:200px;box-sizing:border-box;padding:8px;font-size:15px'>\(Self.sentence)</div>"
        let (_, view) = try await opened("<table width='800' bgcolor='#ffffff'><tr><td style='padding:0 40px'><div style='width:720px;font-size:0'>\(part)\(part)\(part)</div></td></tr></table>")
        let parts = await boxes(".part", in: view)
        #expect(parts.count == 3 && parts.allSatisfy { $0.width > 300 }, "\(parts)")
        await expectThatItFits(view)
    }

    /// The amount beside it would only stay on one line if all of the row were drawn much smaller.
    @Test(arguments: [360.0, 402]) func whatWasOrderedIsAsLargeAsTheRest(width: Double) async throws {
        let (_, view) = try await opened("""
        <table width="580" align="center" cellpadding="0" cellspacing="0" bgcolor="#ffffff"><tr><td width="10">&nbsp;</td><td width="560"><div style="margin:10px 30px;border:1px solid #dddddd"><table width="498" cellpadding="10" cellspacing="0"><tr>
        <td width="100"><img width="80" height="80" src="\(picture(80, 80))"></td><td class="words" style="font-size:14px">青瓷茶壶配橡木壶盖、手工制作数量有限、礼盒包装附赠<br><span style="color:#999999">x1</span></td>
        <td class="sum" width="110" align="right" style="font-size:15px">CNY 92,763.04</td></tr></table></div></td><td width="10">&nbsp;</td></tr></table>
        """, width: width)
        let size = await number("document.querySelector('.words').getBoundingClientRect().height / document.querySelector('.words').offsetHeight * parseFloat(getComputedStyle(document.querySelector('.words')).fontSize)", in: view)
        #expect(size > 12, "\(size)")
        #expect(await lines(".sum", in: view) == [["CNY92,763.04"]])
        await expectThatItFits(view)
    }

    /// Below a picture, words may as well go on in the next line. All would be small for them.
    @Test(arguments: [335.0, 402]) func wordsBelowPicturesKeepTheirSize(width: Double) async throws {
        let goods = "<td width='180' valign='top' style='padding:10px'><img width='160' height='100' src='\(picture(160, 100))'><p class='words'>A few words below it</p></td>"
        let (_, view) = try await opened("<table width='600' bgcolor='#ffffff'><tr>\(goods)\(goods)\(goods)</tr></table>", width: width)
        let size = await number("document.querySelector('.words').getBoundingClientRect().height / document.querySelector('.words').offsetHeight * parseFloat(getComputedStyle(document.querySelector('.words')).fontSize)", in: view)
        #expect(size > 13, "\(size)")
        await expectThatItFits(view)
    }

    /// Of a page that is far too wide, only the part that makes it so gets smaller.
    @Test func whatNeedsMoreRoomIsDrawnSmallerByItself() async throws {
        let (_, view) = try await opened("""
        <table width="750" bgcolor="#ffffff" cellpadding="0" cellspacing="0"><tr><td class="words" style="padding:0 40px;font-size:16px">\(Self.sentence)</td></tr><tr><td><table width="100%"><tr>
        <td align="center" style="padding:20px 40px;font-size:32px;font-weight:bold">可用额度&nbsp;&nbsp;<span class="sum" style="font-size:48px">¥ 28,640.15</span></td>
        <td align="center" style="padding:20px 40px;font-size:32px;font-weight:bold">积分余额&nbsp;&nbsp;<span class="sum" style="font-size:48px">614</span></td></tr></table></td></tr></table>
        """)
        await expectThatItFits(view)
        #expect(await lines(".sum", in: view) == [["¥28,640.15"], ["614"]], "The sign of a currency stays with its amount")
        #expect(await lines("td td", in: view).allSatisfy { $0[0].hasPrefix("可用额度") || $0[0].hasPrefix("积分余额") }, "And no word is divided for it")
        #expect(await number("parseFloat(document.getElementById('mail').style.zoom) || 1", in: view) >= 0.8)
    }

    /// Its sheet gives a picture one measure only, or says how low it may get.
    @Test func picturesKeepTheirShape() async throws {
        let (_, view) = try await opened("""
        <html><head><style>.logo{width:auto;height:40px}</style></head><body><table width="600" bgcolor="#ffffff" cellpadding="0" cellspacing="0"><tr><td><img class="logo" src="\(picture(240, 80))"></td></tr>
        <tr><td><img class="large" width="600" style="min-height:300px" src="\(picture(600, 300))"></td></tr></table></body></html>
        """)
        let logo = try #require(await boxes(".logo", in: view).first), large = try #require(await boxes(".large", in: view).first)
        #expect(abs(logo.width / logo.height - 3) < 0.06 && logo.width < 122, "\(logo)")
        #expect(abs(large.width / large.height - 2) < 0.03 && large.width > 390, "\(large)")
    }

    /// The room between the two was what their columns left of the page.
    @Test func wordsDoNotTouchThePictureBesideThem() async throws {
        let column = { (side: String, content: String) in "<td align='\(side)' valign='top'><table width='255' style='max-width:100%' cellpadding='0' cellspacing='0'><tr><td align='left'>\(content)</td></tr></table></td>" }
        let photo = "<img class='photo' style='display:block;max-width:100%' width='255' src='\(picture(255, 140))'>"
        let (_, view) = try await opened("<table width='600' bgcolor='#ffffff' cellpadding='0' cellspacing='0'><tr>\(column("left", photo))\(column("right", "<div class='words' style='font-size:16px'>\(Self.sentence)</div>"))</tr></table>")
        let picture = try #require(await boxes(".photo", in: view).first), written = try #require(await words(".words", in: view).first)
        #expect(written.minX >= picture.maxX + 8 || written.minY >= picture.maxY, "\(written) beside \(picture)")
        await expectThatItFits(view)
    }

    /// As the mail wants it, only a part of the picture is seen: as high as the bar beside it.
    @Test func aPictureThatIsCutToItsBoxFillsIt() async throws {
        let (_, view) = try await opened("""
        <html><head><style>.photo{width:100%;height:380px;object-fit:cover} @media (max-width:600px){.photo{height:210px !important}}</style></head>
        <body><table width="100%" bgcolor="#ffffff" cellpadding="0" cellspacing="0"><tr><td><img class="photo" style="display:block" width="575" src="\(picture(575, 380))"></td><td width="60" bgcolor="#2040a0">&nbsp;</td></tr><tr><td colspan="2">\(Self.sentence)</td></tr></table></body></html>
        """)
        #expect(await boxes(".photo", in: view).first.map { abs($0.height - 210) < 2 && $0.width > 300 } == true)
    }

    /// The room beside the words of a button, and between the signs of a sender, may be cells with nothing in them.
    @Test func emptyCellsKeepApartWhatIsBesideThem() async throws {
        let button = { (words: String) in "<td class='button' align='center' bgcolor='#1a6cff'><table cellpadding='0' cellspacing='0'><tr><td width='10'></td><td align='center' height='40'><a class='label' style='color:#ffffff;font-size:14px;font-weight:bold'>\(words)</a></td><td width='10'></td></tr></table></td>" }
        let buttons = ["SHOP NEW BAGS", "SHOP TOTE BAGS", "SHOP HOBO BAGS"].map(button).joined(separator: "<td width='2'></td>")
        let signs = ["#3060c0", "#30a060", "#c06030"].map { "<td width='24'><img class='sign' width='24' height='24' src='\(picture(24, 24, $0))'></td><td width='10'>&nbsp;</td>" }.joined()
        let (_, view) = try await opened("""
        <table width="600" bgcolor="#ffffff" cellpadding="0" cellspacing="0"><tr><td style="padding:20px">\(Self.sentence)</td></tr><tr><td><table width="600" cellpadding="0" cellspacing="0"><tr>\(buttons)</tr></table></td></tr>
        <tr><td><table cellpadding="0" cellspacing="0"><tr>\(signs)</tr></table></td></tr></table>
        """)
        let shown = await boxes(".button", in: view), labels = await words(".label", in: view), found = await boxes(".sign", in: view)
        #expect(shown.count == 3 && zip(shown, labels).allSatisfy { $1.minX - $0.minX >= 4 && $0.maxX - $1.maxX >= 4 }, "\(labels) on \(shown)")
        #expect(found.count == 3 && zip(found, found.dropFirst()).allSatisfy { $1.minX - $0.maxX >= 4 && abs($1.minY - $0.minY) < 1 }, "\(found)")
        await expectThatItFits(view)
    }

    /// Its place is given by numbers, and so is that of the line below.
    @Test func aLineWithAPlaceOfItsOwnStaysOne() async throws {
        let line = { (top: Int, words: String) in "<span class='line' style='position:absolute;left:70px;top:\(top)px;white-space:nowrap;font-size:14px'>\(words)</span>" }
        let (_, view) = try await opened("<table width='640' bgcolor='#ffffff' cellpadding='0' cellspacing='0'><tr><td>\(Self.sentence)</td></tr><tr><td><div style='position:relative;width:120px;height:60px'>\(line(4, "Opening hours"))\(line(28, "Harbour Street 4"))</div></td></tr></table>")
        #expect(await lines(".line", in: view).map(\.count) == [1, 1])
        await expectThatItFits(view)
    }

    /// Only the pictures in a box give it a height, and a part of it has a picture behind it.
    @Test func aPictureBehindABoxComesWithThoseInIt() async throws {
        let (_, view) = try await opened("""
        <table width="600" cellpadding="0" cellspacing="0"><tr><td class="box" style="background:url(\(picture(600, 200, "#3060c0"))) no-repeat"><img width="600" src="\(picture(600, 200, "#30c060"))"></td></tr><tr><td style="padding:20px">\(Self.sentence)</td></tr></table>
        """)
        #expect(await view.run("return getComputedStyle(document.querySelector('.box')).backgroundImage.startsWith('url(')") as? Bool == true)
    }

    /// Kept apart by spaces at which no line may end, they would be one line of any length.
    @Test func theWordsOfAMenuGoOnInTheNextLine() async throws {
        let menu = ["Breads and pastry", "Coffee", "The bakery", "Opening hours", "Find us"].map { "<a class='entry' style='font-size:15px'>\($0)</a>" }.joined(separator: String(repeating: "&nbsp;", count: 12))
        let (_, view) = try await opened("<table width='600' bgcolor='#ffffff' cellpadding='16'><tr><td align='center'>\(menu)</td></tr><tr><td class='words' style='font-size:16px'>&nbsp;&nbsp;&nbsp;&nbsp;\(Self.sentence)</td></tr></table>")
        await expectThatItFits(view)
        #expect(await number("parseFloat(document.getElementById('mail').style.zoom) || 1", in: view) == 1)
        let found = await words(".entry", in: view)
        #expect(found.count == 5 && zip(found, found.dropFirst()).allSatisfy { $1.minY > $0.maxY - 4 || $1.minX - $0.maxX > 20 }, "\(found)")
        #expect(await lines(".entry", in: view).allSatisfy { $0.count == 1 })
        // The same spaces before a paragraph set its first line in.
        #expect(await view.run("return document.querySelector('.words').textContent.startsWith('\\u00a0\\u00a0\\u00a0\\u00a0')") as? Bool == true)
    }

    /// Its table was as wide as the desk allows, with hardly any room between its words.
    @Test(arguments: [360.0, 402]) func theWordsOfAMenuStayApart(width: Double) async throws {
        let menu = ["New arrivals", "Kitchen", "Living room", "Garden", "Sale"].map { "<td align='center'><a class='entry' style='font-size:15px'>\($0)</a></td>" }.joined()
        let (_, view) = try await opened("<table width='600' bgcolor='#ffffff' cellpadding='0' cellspacing='0'><tr><td><table width='100%' cellpadding='0' cellspacing='0'><tr>\(menu)</tr></table></td></tr><tr><td style='padding:20px'>\(Self.sentence)</td></tr></table>", width: width)
        let found = await words(".entry", in: view)
        #expect(found.count == 5 && zip(found, found.dropFirst()).allSatisfy { $1.minX - $0.maxX >= 5 }, "\(found)")
    }

    /// Three signs are as easily divided as a long word, when they are large.
    @Test func largeWordsStayWhole() async throws {
        let figure = "<td width='50%' style='padding:0 50px'><div class='figure' style='font-size:66px;font-weight:bold'>86%</div><div>of all letters</div></td>"
        let (_, view) = try await opened("<table width='100%' style='table-layout:fixed' bgcolor='#ffffff' cellpadding='0' cellspacing='0'><tr>\(figure)\(figure)</tr></table>")
        #expect(await lines(".figure", in: view) == [["86%"], ["86%"]])
        await expectThatItFits(view)
    }

    /// The word with the most letters need not be the widest.
    @Test func eachOfSeveralLargeWordsStaysWhole() async throws {
        let (_, view) = try await opened("<table width='100%' bgcolor='#ffffff' cellpadding='0' cellspacing='0'><tr><td class='head' style='font:56px Arial;word-break:break-word'>Illustrations of WOMENSWEAR</td></tr></table>")
        #expect(await lines(".head", in: view) == [["Illustrationsof", "WOMENSWEAR"]])
        await expectThatItFits(view)
    }

    /// Where a line is meant to be the only one, it may be lower than its letters are high. Here it becomes several.
    @Test(arguments: [100, 135]) func linesDoNotStandOnEachOther(size: Int) async throws {
        var page = MailPage()
        page.textSize = size
        let link = { (name: String) in "<a href='https://example.com/\(name)' style='padding:1px 5px;background:#00b0ff;font-weight:bold'>\(name)</a>" }
        let (_, view) = try await opened("""
        <div style="background:#3090f0;color:#ffffff;padding:15px"><h1 class="head" style="font-size:44px;line-height:.85">Open again after the long winter</h1>
        <p class="words" style="font-size:14px;line-height:.6">This mail was written by a machine, please do not answer it | \(link("Harbour")) | \(link("Tower"))</p></div>
        """, page: page)
        let distance = { (selector: String) in await number("""
        (() => {
          const range = document.createRange();
          range.selectNodeContents(document.querySelector('\(selector)'));
          const places = [...range.getClientRects()].filter(({ width }) => width > 1);
          const middles = [...new Set(places.map(({ top, bottom }) => Math.round((top + bottom) / 2)))].sort((one, other) => one - other);
          return Math.min(...middles.slice(1).map((middle, n) => middle - middles[n]).filter((step) => step > 3)) / parseFloat(getComputedStyle(document.querySelector('\(selector)')).fontSize);
        })()
        """, in: view) }
        #expect(await distance(".words") > 1)
        // A heading may be set as close as that.
        let head = await distance(".head")
        #expect(head > 0.8 && head < 0.9, "\(head)")
    }

    /// Nor in the same place, where they were to have no height at all: pictures have no gap between them then.
    @Test func linesWithoutAHeightStandBelowEachOther() async throws {
        let link = { (name: String) in "<a href='https://example.com/\(name)'>\(name)</a>" }
        let (_, view) = try await opened("""
        <div style="background:#f4f4f4;line-height:0"><p class="words" style="font-size:22px"><b>Did you know</b> that you can shop by \(link("age")) or by \(link("price"))?</p></div>
        """)
        let shown = await lines(".words", in: view)[0], place = try #require(await words(".words", in: view).first)
        #expect(shown.count == 2 && place.height > 40, "\(shown) in \(place)")
    }

    /// On a desk, the words below a heading may be as large as one. Here they would be much larger than all others.
    @Test func longTextIsNoHeading() async throws {
        let (_, view) = try await opened("""
        <table width="640" bgcolor="#ffffff" cellpadding="20"><tr><td class="head" style="font-size:40px;font-weight:bold">Open again</td></tr><tr><td class="words" style="font-size:26px">\(Self.sentence)\(Self.sentence)</td></tr>
        <tr><td style="font-size:13px">\(String(repeating: Self.sentence, count: 4))</td></tr></table>
        """)
        let size = { (selector: String) in await number("parseFloat(getComputedStyle(document.querySelector('\(selector)')).fontSize) * (parseFloat(document.getElementById('mail').style.zoom) || 1)", in: view) }
        let (head, words) = (await size(".head"), await size(".words"))
        #expect(words >= 16 && words < 20 && head > words * 1.3, "\(head) \(words)")
    }

    /// Its sender says where a line ends in three points. The parts beside it stay where they are for that.
    @Test func aLineThatIsCutShortStaysOne() async throws {
        let card = { (name: String) in "<td width='50%'><table width='100%' style='table-layout:fixed'><tr><td class='name' width='62%'><div style='width:100%;overflow:hidden;white-space:nowrap;text-overflow:ellipsis;font-size:13px'>\(name)</div></td><td class='date' width='38%' align='right' style='font-size:12px'>04/06/26</td></tr></table></td>" }
        let (_, view) = try await opened("<table width='600' bgcolor='#ffffff' cellpadding='8'><tr>\(card("The old customs house at the harbour"))\(card("Tower"))</tr></table>")
        let names = await boxes(".name", in: view), dates = await words(".date", in: view)
        #expect(names.count == 2 && names.allSatisfy { $0.height < 30 } && abs(names[0].minY - names[1].minY) < 2, "\(names)")
        #expect(await lines(".date", in: view) == [["04/06/26"], ["04/06/26"]])
        #expect(zip(names, dates).allSatisfy { $1.minX >= $0.maxX - 1 } && dates[1].maxX <= 402, "\(dates)")
        await expectThatItFits(view)
    }

    /// It only says how narrow it may get, and is drawn as wide as that.
    @Test func aPartKeepsItsShareOfThePage() async throws {
        let (_, view) = try await opened("""
        <table width="600" bgcolor="#ffffff" cellpadding="0" cellspacing="0"><tr><td align="center" style="padding:20px 0"><table class="part" style="min-width:300px" cellpadding="0" cellspacing="0"><tr><td><img width="100%" src="\(picture(300, 300))"></td></tr></table></td></tr><tr><td>\(Self.sentence)</td></tr></table>
        """)
        #expect(await boxes(".part", in: view).first.map { $0.width > 180 && $0.width < 300 && abs($0.midX - 201) < 3 } == true)
    }

    // MARK: Mail made for phones as well

    /// Some mail takes the gaps between its parts away with letters of no size. In the type of a letter, all would have that.
    @Test func wordsKeepTheSizesOfTheirOwn() async throws {
        let (_, view) = try await opened("""
        <html><head><style>.head{font-size:40px;line-height:44px} .words{font-size:17px;line-height:25px} @media only screen and (max-width:736px){.head{font-size:28px!important;line-height:32px!important}}</style></head>
        <body><div style="font-size:0"><div class="head">Now in silver</div><div class="words">\(Self.sentence)</div></div></body></html>
        """)
        #expect(await boxes(".head", in: view).first.map { abs($0.height - 32) < 1 } == true)
        #expect(await boxes(".words", in: view).first.map { $0.height > 40 } == true)
        #expect(await number("parseFloat(getComputedStyle(document.querySelector('.words')).fontSize)", in: view) == 17)
    }

    /// The program these rules are for finds them by an attribute of the page. They are as good for any other phone.
    @Test func rulesForOneProgramCount() async throws {
        let (_, view) = try await opened("""
        <html><head><style>@media only screen and (max-width:600px){ body[yahoo] .part{display:block!important;width:100%!important} }</style></head><body yahoo="fix">
        <table width="100%" bgcolor="#ffffff" cellpadding="0" cellspacing="0"><tr><td class="part" width="50%">\(Self.sentence)</td><td class="part" width="50%">\(Self.sentence)</td></tr></table></body></html>
        """)
        let parts = await boxes(".part", in: view)
        #expect(parts.count == 2 && parts.allSatisfy { $0.width > 350 } && parts[1].minY >= parts[0].maxY - 1, "\(parts)")
    }

    /// It has a name for one of its parts that the reader has for the whole mail.
    @Test func theNamesInAMailAreItsOwn() async throws {
        let (_, view) = try await opened("""
        <html><head><style>#mail{background:#123456;color:#ffffff;padding:30px} #mail p{font-size:21px}</style></head>
        <body><table width="100%" cellpadding="0" cellspacing="0"><tr><td><div id="mail" class="part"><p class="words">\(Self.sentence)</p></div></td></tr></table></body></html>
        """)
        #expect(await view.run("return getComputedStyle(document.querySelector('.part')).backgroundColor") as? String == "rgb(18, 52, 86)")
        #expect(await number("parseFloat(getComputedStyle(document.querySelector('.words')).fontSize)", in: view) == 21)
        #expect(await number("document.querySelectorAll('#mail').length", in: view) == 1)
    }

    /// A single picture is wider than the page. All the rest looks as its sender wanted it on a phone.
    @Test func onlyThePictureThatIsTooWideGivesWay() async throws {
        let (_, view) = try await opened("""
        <html><head><style>@media (max-width:600px){ .page{width:100%!important} .words{padding:30px!important;font-size:19px!important} }</style></head>
        <body><table class="page" width="600" bgcolor="#ffffff" cellpadding="0" cellspacing="0"><tr><td class="words">\(String(repeating: Self.sentence, count: 3))</td></tr><tr><td><img class="wide" width="560" height="280" src="\(picture(560, 280))"></td></tr></table></body></html>
        """)
        let wide = try #require(await boxes(".wide", in: view).first), words = try #require(await words(".words", in: view).first)
        #expect(wide.maxX <= 402 && abs(wide.width / wide.height - 2) < 0.03, "\(wide)")
        #expect(abs(words.minX - 30) < 1 && words.maxX <= 372, "\(words)")
        #expect(await number("parseFloat(getComputedStyle(document.querySelector('.words')).fontSize)", in: view) == 19)
        await expectThatItFits(view)
    }

    /// Made for a phone that is somewhat wider. Drawn a little smaller, nothing of it has to move.
    @Test func aPageForAWiderPhoneIsDrawnSmaller() async throws {
        let (_, view) = try await opened("""
        <html><head><style>@media (max-width:600px){ .page{width:480px!important} .words{font-size:17px!important} }</style></head>
        <body><table class="page" width="640" bgcolor="#ffffff" cellpadding="20" cellspacing="0"><tr><td class="words">\(String(repeating: Self.sentence, count: 3))</td></tr></table></body></html>
        """)
        let page = try #require(await boxes(".page", in: view).first)
        #expect(abs(page.minX) < 1 && abs(page.width - 402) < 1.5, "\(page)")
        #expect(await number("document.querySelector('.page').offsetWidth", in: view) == 480)
        await expectThatItFits(view)
    }

    /// What is on its way to its new size, and never gets there while it is measured, would be too wide.
    @Test func whatGoesOverIntoAnotherSizeIsThereAtOnce() async throws {
        let (_, view) = try await opened("""
        <html><head><style>* {transition:all 30s!important}</style></head>
        <body><table width="640" bgcolor="#ffffff"><tr><td class="words" style="padding:20px">\(String(repeating: Self.sentence, count: 3))</td></tr></table></body></html>
        """)
        #expect(await words(".words", in: view).first.map { $0.minX >= 8 && $0.maxX <= 394 && $0.width > 300 } == true)
        #expect(await number("parseFloat(document.getElementById('mail').style.zoom) || 1", in: view) == 1)
        await expectThatItFits(view)
    }

    // MARK: Mail that was sent on

    /// Folded away as a quote, there would be nothing to see but three points.
    @Test(arguments: ["", "<p>Begin forwarded message:</p>", "<p>转发的邮件：</p>"]) func aMailThatIsAllQuotedIsOpen(above: String) async throws {
        let quoted = "<blockquote type='cite'><table class='page' width='600' bgcolor='#123456' cellpadding='20'><tr><td style='color:#ffffff'>\(Self.sentence)</td></tr></table></blockquote>"
        let (mail, view) = try await opened(above + quoted)
        #expect(mail.isSheet)
        #expect(await boxes(".waft-more", in: view).isEmpty)
        #expect(await boxes(".page", in: view).first.map { $0.height > 40 && $0.maxX <= 402 } == true)
        // Below words of its own, it is what came before.
        let (_, reply) = try await opened("<p>What do you think?</p>" + above + quoted)
        #expect(await boxes(".waft-more", in: reply).count == 1)
        #expect(await boxes(".page", in: reply).first?.height == 0)
    }

    /// Lines end where they should, and not where they do in the source of the mail.
    @Test(arguments: ["", "background:#f0f0f0;padding:10px"]) func wordsRunOnWhateverTheirPartIsCalled(style: String) async throws {
        let part = "<div class='text' style='\(style)'>The keys are\n          with the\n          neighbours.</div>"
        for html in ["<div><p>Hello,</p>\(part)</div>", part] {
            if html == part, style.isEmpty { continue }
            let (_, view) = try await opened(html)
            #expect(await lines(".text", in: view) == [["Thekeysarewiththeneighbours."]], "\(html)")
        }
    }

    /// Only the mail that was passed on is drawn smaller. What someone wrote above it is as large as in any other.
    @Test(arguments: ["@media (max-width:600px){ .page{width:440px!important} }", ".page{width:1200px} .words{font-size:34px;line-height:48px}"])
    func whatIsWrittenAboveAWideMailKeepsItsSize(style: String) async throws {
        let (mail, view) = try await opened("""
        <div class="note">\(Self.sentence)</div><div><br></div><div>---------- Forwarded message ---------</div>
        <div><style>\(style)</style><table class="page" width="640" bgcolor="#ffffff" cellpadding="20"><tr><td class="words">\(String(repeating: Self.sentence, count: 4))</td></tr></table></div>
        """)
        #expect(mail.isSheet)
        let note = await scale(".note", in: view), page = await scale(".page", in: view)
        #expect(note == 1 && page < 0.9, "\(note) \(page)")
        #expect(await boxes(".page", in: view).first.map { $0.maxX <= 402 && $0.width > 360 } == true)
        await expectThatItFits(view)
    }

    /// Some programs set it in on both sides, by as much as on a desk.
    @Test func aMailThatWasPassedOnHasTheWidthOfThePage() async throws {
        var page = MailPage()
        page.opensQuotes = true
        let (mail, view) = try await opened("""
        <div>Have a look.</div><blockquote type="cite"><div>Begin forwarded message:</div><table class="page" width="600" bgcolor="#123456" cellpadding="20"><tr><td style="color:#ffffff">\(Self.sentence)</td></tr></table></blockquote>
        """, page: page)
        #expect(mail.isSheet)
        let passedOn = try #require(await boxes(".page", in: view).first)
        #expect(passedOn.minX <= 36 && passedOn.maxX >= 380, "\(passedOn)")
    }

    /// A mail may have its links white, for a dark part of its page. An address that is only written somewhere
    /// else becomes a link as well, and was white on white.
    @Test func aWrittenAddressIsAsReadableAsTheWordsAroundIt() async throws {
        let (_, view) = try await opened("""
        <html><head><style>a{color:#ffffff}</style></head><body><table width="600" bgcolor="#ffffff" cellpadding="20"><tr><td class="words" style="color:#222222">Write to news@example.com</td></tr>
        <tr><td bgcolor="#123456"><a class="link" href="https://example.com">Open the page</a></td></tr></table></body></html>
        """)
        #expect(await view.run("return getComputedStyle(document.querySelector('.words a')).color") as? String == "rgb(34, 34, 34)")
        #expect(await view.run("return getComputedStyle(document.querySelector('.link')).color") as? String == "rgb(255, 255, 255)")
    }

    /// The looks of the mail below reach what stands above it as well. Lines without a height were all in one place.
    @Test func linesThatHaveNoHeightDoNotStandOnEachOther() async throws {
        let (_, view) = try await opened("""
        <div><style>div{line-height:0px}</style><div style="font-size:12px;background:#efefef;padding:8px"><div class="line"><b>发件人:</b> 示例</div><div class="line"><b>发送时间:</b> 2026年12月29日</div><div class="line"><b>主题:</b> 示例</div></div>
        <table width="600" bgcolor="#123456" cellpadding="20"><tr><td style="color:#ffffff;line-height:24px">\(Self.sentence)</td></tr></table></div>
        """)
        let lines = await words(".line", in: view)
        #expect(lines.count == 3 && zip(lines, lines.dropFirst()).allSatisfy { $1.midY - $0.midY >= 11 }, "\(lines)")
    }

    // MARK: Heights and edges

    @Test func aBoxGrowsWithItsWords() async throws {
        let (_, view) = try await opened("""
        <div style="width:640px;background:#f4f4f4"><div class="box" style="width:600px;height:44px;font-size:15px">\(String(repeating: Self.sentence, count: 3))</div><p class="next">Best regards</p></div>
        """)
        let above = try #require(await words(".box", in: view).first), next = try #require(await words(".next", in: view).first)
        #expect(next.minY >= above.maxY - 1, "\(above) \(next)")
    }

    /// Such a page is as wide as any it is given, and then a little more.
    @Test func aMailThatIsAlwaysALittleTooWideDoesNotMove() async throws {
        let (mail, view) = try await opened("<table width='100%' bgcolor='#eeeeee' style='position:relative;left:3px'><tr><td>\(String(repeating: Self.sentence, count: 4))</td></tr></table>")
        #expect(mail.isSheet)
        #expect(await view.run("return !document.querySelector('.waft-wide')") as? Bool == true)
        #expect(await words("td", in: view).first.map { $0.minX >= 4 && $0.maxX <= 402 } == true)
    }

    /// The page is a share of a wider one there, and has only the rest of this one here.
    @Test func aPageWithRoomBesideItGetsThat() async throws {
        let (_, view) = try await opened("""
        <html><head><style>.page{width:80%;margin:20px auto;max-width:800px;min-width:600px}</style></head>
        <body><div class="page"><div style="background:#4ea3f2;color:#ffffff;padding:15px">一条新的通知</div><div class="words" style="border:1px solid #dddddd;background:#f7f7f7;padding:15px">\(Self.sentence)</div></div></body></html>
        """)
        let page = try #require(await boxes(".page", in: view).first)
        #expect(page.minX >= 14 && page.minX <= 18 && page.maxX >= 384 && page.maxX <= 388, "\(page)")
    }

    /// A card with a frame of its own would look cut off without the ground around it.
    @Test func aCardKeepsItsPlaceOnItsGround() async throws {
        let card = "<tr><td align='center' style='padding:16px 0'><table class='card' width='540' bgcolor='#ffffff' style='border-radius:16px' cellpadding='0' cellspacing='0'><tr><td><img width='540' height='200' src='\(picture(540, 200))'></td></tr><tr><td style='padding:20px'>\(Self.sentence)</td></tr></table></td></tr>"
        let (_, view) = try await opened("<table width='600' bgcolor='#d8e4dc' cellpadding='0' cellspacing='0'>\(card)\(card)\(card)</table>")
        let cards = await boxes(".card", in: view)
        #expect(cards.count == 3 && cards.allSatisfy { $0.minX >= 12 && $0.minX <= 24 && abs(402 - $0.maxX - $0.minX) < 2 }, "\(cards)")
    }

    /// A bar in a colour begins where the page does, with no light strip above it.
    @Test func aBarStandsAtTheTop() async throws {
        let (_, view) = try await opened("<table width='100%' cellpadding='0' cellspacing='0'><tr><td class='bar' bgcolor='#123456' align='center' style='padding:5px;color:#ffffff;font-size:13px'>Free delivery this week</td></tr><tr><td style='padding:20px'>\(Self.sentence)</td></tr></table>")
        let bar = try #require(await boxes(".bar", in: view).first)
        #expect(bar.minY < 1 && bar.minX < 1 && bar.maxX > 401, "\(bar)")
    }

    /// A mail without margins was written for a page that has some. All that stands in one line there does so here.
    @Test func aButtonMovesInWithTheWordsAboveIt() async throws {
        let (_, view) = try await opened("""
        <html><head><style>body{margin:0}</style></head><body><table width="100%" bgcolor="#ffffff" cellpadding="0" cellspacing="0"><tr><td><p class="words">\(Self.sentence)</p>
        <table cellpadding="0" cellspacing="0"><tr><td class="button" bgcolor="#1a6cff" style="padding:12px 24px;border-radius:6px"><a style="color:#ffffff">Open the list</a></td></tr></table></td></tr></table></body></html>
        """)
        let words = try #require(await words(".words", in: view).first), button = try #require(await boxes(".button", in: view).first)
        #expect(words.minX >= 15 && abs(button.minX - words.minX) < 1.5, "\(words) \(button)")
    }

    /// All of the mail in a box with a place of its own takes up no room, and the page would end where it begins.
    @Test func aMailInAFloatingBoxIsThere() async throws {
        let (mail, view) = try await opened("<div class='page' style='position:absolute;left:50%;margin-left:-300px;width:600px;background:#f4f4f4'><p>\(String(repeating: Self.sentence, count: 5))</p></div>")
        let page = try #require(await boxes(".page", in: view).first)
        #expect(page.minX >= -1 && page.maxX <= 403 && page.height > 100 && mail.height >= page.maxY - 1, "\(page) in \(mail.height)")
    }

    @Test func whatReachesBelowTheEndIsSeen() async throws {
        let (mail, view) = try await opened("""
        <div style="position:relative;width:700px;background:#ffffff"><table width="700" border="1" cellpadding="10">\(row(["付款单位", "示例贸易有限公司", "收款日期", "2026年12月28日"]))\(row(["收款单位", "示例科技（上海）有限公司", "经办人", "李思远"]))</table>
        <img class="stamp" width="150" height="150" src="\(picture(150, 150))" style="position:absolute;right:60px;top:20px"></div>
        """)
        let stamp = try #require(await boxes(".stamp", in: view).first)
        #expect(mail.height >= stamp.maxY - 1, "\(stamp) in \(mail.height)")
    }

    /// Its box is moved far down from where it would be, with most of the mail in it.
    @Test func whatStandsFarBelowTheEndIsSeen() async throws {
        let (_, view) = try await opened("<table width='100%' bgcolor='#eeeeee'><tr><td><div style='height:200px'><div class='words' style='position:relative;top:900px'>\(String(repeating: Self.sentence, count: 3))</div></div></td></tr></table>")
        let words = try #require(await words(".words", in: view).first)
        #expect(await number("document.getElementById('mail').getBoundingClientRect().bottom", in: view) >= words.maxY - 1)
    }

    /// Something that only a few programs show has its place there.
    @Test func aPageEndsSoonAfterItsWords() async throws {
        let (_, view) = try await opened("""
        <html><head><style>@media (max-width:600px){.page{min-height:3500px}}</style></head><body><div class="page"><table width="100%" bgcolor="#efefef"><tr><td><img width="100%" src="\(picture(600, 300))"><p>\(Self.sentence)</p></td></tr></table></div></body></html>
        """)
        #expect(await number("document.getElementById('mail').offsetHeight", in: view) < 600)
        // What is drawn below them is not empty.
        let (_, drawn) = try await opened("""
        <table width="100%" cellpadding="0" cellspacing="0"><tr><td height="1600"><div style="height:1600px;background:url(\(picture(400, 1600))) no-repeat"><p>\(Self.sentence)</p></div></td></tr></table>
        """)
        #expect(await number("document.getElementById('mail').offsetHeight", in: drawn) >= 1590)
    }

    @Test func repliesInRepliesKeepTheirRoom() async throws {
        let mail = (1...9).reduce("<p class=\"first\">\(Self.sentence)</p>") { "<p>Answer \($1)</p><div style=\"margin-left:40px;padding-left:10px;border-left:1px solid #ccc\"><blockquote style=\"margin:0 0 0 40px\">\($0)</blockquote></div>" }
        var page = MailPage()
        page.opensQuotes = true
        let (_, view) = try await opened("<table width='640' bgcolor='#ffffff'><tr><td>\(mail.replacing("<div style=\"margin-left:40px;padding-left:10px;border-left:1px solid #ccc\">", with: "").replacing("</div>", with: ""))</td></tr></table>", page: page)
        #expect(await words(".first", in: view).first.map { $0.width > 200 && $0.maxX <= 402 } == true)
    }

    /// Of a long correspondence, only the first answers are set in. The last ones had a few letters in each line.
    @Test(arguments: ["<blockquote style=\"margin:0 0 0 .8ex;border-left:1px solid #ccc;padding-left:1ex\">", "<div style=\"margin-left:40px;padding-left:10px;border-left:1px solid #ccc\">"])
    func thirtyAnswersKeepTheirRoom(_ start: String) async throws {
        let end = start.hasPrefix("<div") ? "</div>" : "</blockquote>"
        let mail = (1...30).reduce("<p class=\"first\">\(Self.sentence)</p>") { "<p>Answer \($1)</p>\(start)\($0)\(end)" }
        var page = MailPage()
        page.opensQuotes = true
        let (_, view) = try await opened("<p>Thank you.</p>\(mail)", page: page)
        #expect(await words(".first", in: view).first.map { $0.width > 240 && $0.maxX <= 402 } == true)
        #expect(await number("parseFloat(document.getElementById('mail').style.zoom) || 1", in: view) == 1)
    }

    /// Text from right to left has the line where it begins. With ours at the left as well, there was one on each side.
    @Test func aReplyFromRightToLeftHasOneLineBesideIt() async throws {
        var page = MailPage()
        page.opensQuotes = true
        let (_, view) = try await opened("""
        <div dir="rtl"><p>شكرا جزيلا لك.</p><blockquote style="margin:0 .8ex 0 0;border-right:1px solid #ccc;padding-right:1ex"><p>هل نلتقي غدا في المكتب؟</p></blockquote></div>
        """, page: page)
        #expect(await view.run("""
        return [...document.querySelectorAll("#mail *")].every((one) => getComputedStyle(one).borderLeftStyle === "none")
        """) as? Bool == true)
    }

    /// A report has its log in a field as wide as eighty letters. For its sake, all of the mail was drawn half as large.
    @Test func aFieldForALogDoesNotMakeTheMailSmall() async throws {
        let (_, view) = try await opened("""
        <table width="95%" cellpadding="0" cellspacing="0" style="font-size:11pt"><tr><td><h2><font color="#0000FF">构建结果</font></h2></td></tr><tr><td><ul><li class="words">构建编号：第 15 次构建</li></ul></td></tr>
        <tr><td><textarea cols="80" rows="30" readonly style="font-family:Courier New">[INFO] BUILD SUCCESS</textarea></td></tr></table>
        """)
        #expect(await scale(".words", in: view) == 1)
        #expect(await boxes("textarea", in: view).first.map { $0.width > 300 && $0.maxX <= 402 } == true)
        await expectThatItFits(view)
    }

    /// After a list without a proper end, all that follows is in it, and set in as its lines are. Drawn as small as
    /// it may be, that was still wider than the page.
    @Test func whatIsInAListByMistakeFitsThePage() async throws {
        let (_, view) = try await opened("""
        <html><body style="margin:0"><div style="width:700px;margin:0 auto;background:#ffffff"><ol style="font-size:14px;margin:0 30px"><li>\(Self.sentence)</li></ul>
        <table width="700" cellpadding="0" cellspacing="0"><tr><td width="10">&nbsp;</td><td width="680"><div class="band" style="width:680px;height:220px;background:url(\(picture(680, 220))) no-repeat;color:#ffffff"><div style="font-size:28px;line-height:36px;font-weight:bold">The doors open at six</div></div></td><td width="10">&nbsp;</td></tr></table>
        <table width="700" cellpadding="0" cellspacing="0"><tr><td width="30">&nbsp;</td><td width="640"><table width="640" cellpadding="0" cellspacing="0"><tr><td width="220" valign="top" style="padding:12px;font-size:12px">\(Self.sentence)</td><td valign="top" style="padding:12px;font-size:14px;line-height:1.6">\(Self.sentence)\(Self.sentence)</td></tr></table></td><td width="30">&nbsp;</td></tr></table></div></body></html>
        """)
        #expect(await boxes(".band", in: view).first.map { $0.maxX <= 403 && $0.width > 240 } == true)
        await expectThatItFits(view)
    }

    // MARK: Tables of figures

    private var orders: String {
        let goods = ["加厚羽绒服男士冬季户外防风连帽外套", "无线蓝牙耳机主动降噪超长续航", "家用空气炸锅大容量多功能智能款"]
        let rows = (0..<6).map { row(["DD2026122800000\($0)", "2026-12-1\($0) 10:2\($0):00", goods[$0 % 3], "<span class='label'>1</span>", "<span class='label'>¥1,64\($0).50</span>", "<span class='label'>已完成</span>"]) }.joined()
        let head = row(["订单编号", "下单时间", "商品名称", "数量", "实付金额", "状态"].map { "<span class='label'>\($0)</span>" }, "th")
        return "<table width='800' border='1' cellpadding='8' style='border-collapse:collapse;font-size:13px;background:#ffffff'>\(head)\(rows)</table>"
    }

    @Test(arguments: [360.0, 402]) func shortWordsInATableAreNotDivided(width: Double) async throws {
        let (_, view) = try await opened(orders, width: width)
        await expectThatItFits(view)
        for label in await lines(".label", in: view) { #expect(label.count == 1, "\(label)") }
        #expect(await lines("td:nth-child(2)", in: view).allSatisfy { $0 == [String($0.joined().prefix(10)), String($0.joined().suffix(8))] }, "A date stays whole")
        #expect(await number("parseFloat(getComputedStyle(document.querySelector('td')).fontSize) * (parseFloat(document.querySelector('table').style.zoom) || 1)", in: view) > 7.9)
    }

    private var bill: String {
        let head = row(["类别", "上次示数", "本次示数", "倍率", "用电量（千瓦时）", "单价（元）", "金额（元）", "备注"], "th", "class='head'")
        return "<table width='680' border='1' cellpadding='8' style='border-collapse:collapse;font-size:13px;background:#ffffff'>\(head)\(row(["峰时", "12345.67", "12530.12", "1", "184.45", "0.6170", "113.81", "第一档"]))\(row(["谷时", "8456.20", "8590.75", "1", "134.55", "0.3070", "41.31", "第一档"]))</table>"
    }

    /// A line may end before a bracket, never after it.
    @Test(arguments: [335.0, 402]) func aBracketStaysWithItsWords(width: Double) async throws {
        let (mail, view) = try await opened(bill, width: width)
        let allowed = [["用电量（千瓦时）"], ["用电量", "（千瓦时）"], ["单价（元）"], ["单价", "（元）"], ["金额（元）"], ["金额", "（元）"]]
        let heads = await lines(".head", in: view)
        #expect(heads.count == 8 && heads.allSatisfy { $0.count == 1 || allowed.contains($0) }, "\(heads)")
        // However it is divided on the page, it is found and translated as one.
        #expect(await mail.find("用电量（千瓦时）") == 1)
        let texts = await mail.paragraphs(for: "en")
        #expect(texts.contains("用电量（千瓦时）") && texts.contains("单价（元）"), "\(texts)")
        await mail.showOriginal()
    }

    /// Links beside each other, in a table that would only be a few points too wide.
    private var notice: String {
        """
        <table width="700" bgcolor="#ffffff" cellpadding="0" cellspacing="0"><tr><td style="padding:30px 40px;font-size:14px">您的云服务器即将到期，请及时续费。
        <table class="list" width="620" cellpadding="10" cellspacing="1" bgcolor="#dddddd" style="font-size:13px"><tr bgcolor="#f5f5f6"><td nowrap>实例名称</td><td nowrap>实例ID</td><td nowrap>地域</td><td nowrap>到期时间</td><td nowrap>操作</td></tr>
        <tr bgcolor="#ffffff"><td>生产环境-数据库主节点</td><td>i-bp1a2b3c4d5e6f7g8h9i</td><td>华东1（杭州）</td><td>2027-01-05</td><td class="links" nowrap><a href="https://example.cn/a">续费</a> | <a href="https://example.cn/b">详情</a></td></tr></table></td></tr></table>
        """
    }

    @Test func aTableIsNotCutOffForAFewPoints() async throws {
        let (_, view) = try await opened(notice)
        await expectThatItFits(view)
        #expect(await lines(".links", in: view) == [["续费|详情"]])
        #expect(await boxes(".list", in: view).first.map { $0.minX >= 15 && $0.maxX <= 387 } == true)
    }

    private var payslip: String {
        let heads = ["姓名", "部门", "基本工资", "岗位工资", "绩效奖金", "加班费", "餐补", "交通补贴", "应发合计", "养老保险", "医疗保险", "失业保险", "住房公积金", "专项附加扣除", "个人所得税", "实发工资"]
        let values = ["王晓明", "研发中心", "12,000.00", "3,500.00", "4,820.50", "680.00", "600.00", "300.00", "21,900.50", "960.00", "240.00", "60.00", "1,440.00", "3,000.00", "1,062.35", "18,138.15"]
        return "<p>王晓明，您好：</p><table border='1' cellspacing='0' cellpadding='6' style='border-collapse:collapse;font-size:12px;white-space:nowrap;background:#ffffff'>\(row(heads, "th"))\(row(values))</table>"
    }

    /// The one kind of table that no phone could hold is moved sideways, and is no wider than it has to be.
    @Test func theColumnsOfAWideTableStandCloseTogether() async throws {
        let (_, view) = try await opened(payslip)
        #expect(await view.run("return document.documentElement.scrollWidth <= document.documentElement.clientWidth") as? Bool == true)
        let screens = await number("(({ scrollWidth, clientWidth }) => scrollWidth / clientWidth)(document.querySelector('.waft-table'))", in: view)
        #expect(screens > 1.2 && screens < 2.6, "\(screens)")
        #expect(await lines("td, th", in: view).allSatisfy { $0.count == 1 })
        #expect(await number("Math.max(...[...document.querySelectorAll('td, th')].map((one) => parseFloat(getComputedStyle(one).paddingRight)))", in: view) < 13)
    }

    /// Where a space may not end the line, the last letters of the word after it would stand alone.
    @Test func aWordThatHasRoomInTheNextLineIsNotDivided() async throws {
        let (_, view) = try await opened("<div style='background:#f4f4f4;padding:0 20px'><p class='words' style='font-size:19px;width:135px'><b>AirPods (3rd&nbsp;generation)</b></p></div>")
        let shown = await lines(".words", in: view)[0]
        #expect(shown.joined() == "AirPods(3rdgeneration)" && shown.last == "generation)", "\(shown)")
    }

    @Test func aLongWordGoesOnInTheNextLine() async throws {
        let path = "com.example.warehouse.synchronisation.OrderSynchronisationService.synchroniseOrdersOfTheLastTwentyFourHours"
        let (_, view) = try await opened("""
        <table width="640" bgcolor="#ffffff"><tr><td><table width="600" bgcolor="#f6f8fa"><tr><td><pre style="font-size:12px">ERROR \(path) failed after 3 tries</pre></td></tr></table><p style="font-size:14px">\(Self.sentence)</p></td></tr></table>
        """)
        await expectThatItFits(view)
        #expect(await words("pre", in: view).first.map { $0.maxX <= 402 } == true)
        #expect(await number("parseFloat(document.getElementById('mail').style.zoom) || 1", in: view) > 0.9, "The rest does not get smaller for it")
    }

    // MARK: Laid out more than once

    /// It is each time a picture arrives. The reader would see the lines jump.
    @Test func layingItOutAgainChangesNothing() async throws {
        let at = "return [...document.querySelectorAll('#mail *')].map((one) => { const { x, y, width, height } = one.getBoundingClientRect(); return [x, y, width, height]; })"
        for (name, html) in [("statement", statement), ("orders", orders), ("bill", bill), ("notice", notice), ("payslip", payslip)] {
            let (_, view) = try await opened(html)
            let before = try #require(await view.run(at) as? [[Double]])
            await view.run("waft.setTextSize(100)")
            let after = try #require(await view.run(at) as? [[Double]])
            #expect(before.count == after.count && zip(before, after).allSatisfy { zip($0, $1).allSatisfy { abs($0 - $1) < 1.5 } }, "\(name)")
        }
    }

    /// All of a mail may stand in an element that is meant for words within a line. It is no single paragraph for that,
    /// and with other words in it, its headings stay on their drawings.
    @Test func aTranslationKeepsTheLayout() async throws {
        let (mail, view) = try await opened(statement.replacing("<body>", with: "<body><font face=\"Arial\">").replacing("</body>", with: "</font></body>"))
        let texts = await mail.paragraphs(for: "en")
        #expect(texts.count == 4, "\(texts)")
        await mail.place(Dictionary(uniqueKeysWithValues: texts.map { ($0, $0.replacing(/\p{Han}+/) { _ in "Limit and points" }) }))
        let titles = await boxes(".title", in: view), written = await words(".title", in: view)
        #expect(titles.count == 2 && titles.allSatisfy { $0.width > 360 && abs($0.width / $0.height - 690.0 / 98) < 0.4 }, "\(titles)")
        for (title, words) in zip(titles, written) { #expect(words.width > 60 && words.minX > title.minX && words.maxX < title.maxX && abs(words.midY - title.midY) < 4, "\(words) on \(title)") }
        #expect(await lines(".sum", in: view) == [["￥28,640.15"], ["614"]])
        await expectThatItFits(view)
    }

    /// While a paragraph waits for its translation, a layout may divide it to keep its words whole.
    @Test func theOriginalComesBackWithAllItsWords() async throws {
        let cells = ["金额：￥99.00", "收件人：张三丰", "状态：已签收", "本次配送由仓库直接发出"].map { "<td class='cell' style='padding:4px'>\($0)</td>" }.joined()
        let (mail, view) = try await opened("<table width='100%' bgcolor='#ffffff' cellpadding='0' cellspacing='0' style='font-size:13px'><tr>\(cells)</tr></table>", width: 600)
        let written = "return document.getElementById('mail').textContent.replace(/\\s+/g, '')"
        let before = try #require(await view.run(written) as? String)
        let texts = await mail.paragraphs(for: "en")
        #expect(texts.count == 4, "\(texts)")
        await mail.place([try #require(texts.last): String(repeating: "This delivery came straight from the warehouse. ", count: 6)])
        view.frame.size.width = 320
        view.layoutIfNeeded()
        #expect(try await comesTrue { await view.run("return document.querySelectorAll('waft-whole').length") as? Int ?? 0 > 3 })
        await mail.showOriginal()
        #expect(await view.run(written) as? String == before)
    }

    /// Longer words of another language may reach the edge, where those of the mail did not.
    @Test func aTranslationStaysAwayFromTheEdge() async throws {
        let (mail, view) = try await opened("<table width='100%' bgcolor='#ffffff' cellpadding='0' cellspacing='0'><tr><td align='center'><p class='words' style='font-size:16px'>会议照常举行</p></td></tr></table>")
        let texts = await mail.paragraphs(for: "en")
        #expect(texts == ["会议照常举行"])
        await mail.place(["会议照常举行": String(repeating: Self.sentence, count: 3)])
        let words = try #require(await words(".words", in: view).first)
        #expect(words.height > 60 && words.minX >= 12 && words.maxX <= 390, "\(words)")
    }

    @Test func aSmallPictureMovesInWithTheWordsBelowIt() async throws {
        let (_, view) = try await opened("<div style='background:#f4f4f4'><img width='120' height='30' src='\(picture(120, 30))'><p class='words' style='font-size:15px'>\(String(repeating: Self.sentence, count: 3))</p></div>")
        let sign = try #require(await boxes("#mail img", in: view).first), words = try #require(await words(".words", in: view).first)
        #expect(words.minX >= 15 && words.maxX <= 387 && abs(sign.minX - words.minX) < 2, "\(sign) \(words)")
    }

    @Test func aMailTakesTheWidthOfAPageThatWasTurned() async throws {
        let (_, view) = try await opened("<table width='640' bgcolor='#ffffff' cellpadding='0' cellspacing='0'><tr><td class='words' style='font-size:15px'>\(String(repeating: Self.sentence, count: 6))</td></tr></table>")
        let upright = try #require(await words(".words", in: view).first)
        #expect(upright.minX >= 15 && upright.maxX <= 387, "\(upright)")
        view.frame.size.width = 874
        view.layoutIfNeeded()
        #expect(try await comesTrue { await words(".words", in: view).first.map { $0.width > 560 } == true })
        view.frame.size.width = 402
        view.layoutIfNeeded()
        #expect(try await comesTrue { await words(".words", in: view).first.map { abs($0.minX - upright.minX) < 1 && abs($0.width - upright.width) < 1.5 && abs($0.height - upright.height) < 1.5 } == true })
    }

    /// The words that were found are marked where they stand now, and are still the ones that a step goes to.
    @Test func theMarksStayWhereAPageIsLaidOutAgain() async throws {
        let (mail, view) = try await opened(payslip)
        let last = "return [...(CSS.highlights.get('waft-found') ?? [])].map((one) => `${one}`)"
        let words = try #require(await view.run("return document.querySelector('.waft-table td').textContent.trim()") as? String)
        let count = await mail.find(words)
        #expect(count > 0)
        await mail.goTo(count - 1)
        for size in [135, 100] {
            await view.run("waft.setTextSize(\(size))")
            #expect(await view.run(last) as? [String] == Array(repeating: words, count: count))
            #expect(await view.run("return [...CSS.highlights.get('waft-current')].map((one) => `${one}`)") as? [String] == [words])
        }
        let place = try #require(await view.run("return waft.goTo(0)") as? [String: Double])
        #expect(place["height"].map { $0 > 5 } == true)
    }

    /// The time it takes may grow with the cells, but not with their square, as if each were compared with all others.
    @Test(.timeLimit(.minutes(1))) func aTableOfThousandsOfCellsIsLaidOutSoon() async throws {
        let rows = (0..<300).map { row in "<tr>" + (0..<10).map { "<td width='80' bgcolor='\(($0 + row) % 2 == 0 ? "#dddddd" : "#eeeeee")'>\(row * 10 + $0)</td>" }.joined() + "</tr>" }.joined()
        let mail = MailBody(.letter("<table width='800' cellspacing='0' cellpadding='6' bgcolor='#ffffff'>\(rows)</table>"))
        await mail.load(app)
        let began = Date.now
        let view = try await mail.drawn(width: 402)
        #expect(Date.now.timeIntervalSince(began) < 8)
        await expectThatItFits(view)
    }

    // MARK: Larger text

    @Test func textIsMadeLargerOnce() async throws {
        var page = MailPage()
        page.textSize = 135
        let (_, view) = try await opened("<table width='640' bgcolor='#ffffff'><tr><td class='words' style='font-size:15px;line-height:22px'>\(String(repeating: Self.sentence, count: 3))</td></tr></table>", page: page)
        let size = await number("parseFloat(getComputedStyle(document.querySelector('.words')).fontSize)", in: view)
        #expect(abs(size - 15 * 1.35) < 0.6, "\(size)")
        // The height of the lines is written in points, and grows as well.
        let all = await lines(".words", in: view)[0].count, height = try #require(await boxes(".words", in: view).first).height
        #expect(all > 5 && abs(height / Double(all) - 22 * 1.35) < 1, "\(height) for \(all)")
        await expectThatItFits(view)
    }

    @Test(arguments: [135, 200]) func largerTextStaysOnThePage(size: Int) async throws {
        var page = MailPage()
        page.textSize = size
        let (_, view) = try await opened(statement, page: page)
        await expectThatItFits(view)
        #expect(await lines(".sum", in: view) == [["￥28,640.15"], ["614"]])
        for (title, words) in zip(await boxes(".title", in: view), await words(".title span", in: view)) {
            #expect(words.minX >= title.minX && words.maxX <= title.maxX && words.minY > title.minY - 2 && words.maxY < title.maxY + 2, "\(words) on \(title)")
        }
    }

    /// An amount takes most of its row then. The words before it stood in a column of a few letters.
    @Test func anInvoiceStaysWholeInLargerText() async throws {
        var page = MailPage()
        page.textSize = 200
        let items = [("Annual subscription, 25 seats", "¥1,234,567.89"), ("Setup", "$199.00")].map {
            "<tr><td class='what' width='80%'>\($0)</td><td class='sum' width='20%' align='right'>\($1)</td></tr>"
        }.joined()
        let (_, view) = try await opened("""
        <div style="background:#f4f4f4;padding:45px"><table width="100%" style="font-size:15px;word-break:break-word"><tr><th class="what" align="left">Description</th><th class="sum" align="right">Amount</th></tr>\(items)</table></div>
        """, width: 360, page: page)
        await expectThatItFits(view)
        let what = await lines(".what", in: view)
        #expect(what.count == 3 && what[0] == ["Description"] && what[1].contains { $0.contains("subscription") } && what[2] == ["Setup"], "\(what)")
        #expect(await lines(".sum", in: view) == [["Amount"], ["¥1,234,567.89"], ["$199.00"]])
        let share = await number("(([one, other]) => one / other)(['.what', '.sum'].map((kind) => parseFloat(getComputedStyle(document.querySelectorAll(kind)[1]).fontSize)))", in: view)
        #expect(share > 0.8, "What was bought is as large as what it costs: \(share)")
    }

    /// Columns of a set width do not give way to larger words, which reached into the next one.
    @Test(arguments: [135, 200]) func largerWordsStayInTheirColumns(size: Int) async throws {
        var page = MailPage()
        page.textSize = size
        let cells = ["Loungewear", "Underwear", "Socks"].map {
            "<table cellpadding='0' cellspacing='0' style='border-collapse:separate'><tr><td><a class='kind' style='display:inline-block;padding:10px;font:14px Courier' href='https://example.com/\($0)'>\($0)</a></td></tr></table>"
        }
        let (_, view) = try await opened("<div style='background:#f4f4f4'><table width='100%' cellpadding='0' cellspacing='0' style='table-layout:fixed'>\(row(cells))</table></div>", width: 360, page: page)
        let kinds = await words(".kind", in: view)
        #expect(kinds.count == 3 && zip(kinds, kinds.dropFirst()).allSatisfy { $0.maxX < $1.minX } && kinds.allSatisfy { $0.maxX <= 360 }, "\(kinds)")
        #expect(kinds.allSatisfy { abs($0.height - kinds[0].height) < 1 }, "They stay as large as each other: \(kinds)")
        #expect(await lines(".kind", in: view) == [["Loungewear"], ["Underwear"], ["Socks"]])
    }

    /// In a table that is moved sideways there is room for them.
    @Test(arguments: [100, 135, 200]) func theColumnsOfAWideTableGrowWithTheText(size: Int) async throws {
        var page = MailPage()
        page.textSize = size
        let heads = ["SKU", "Product name", "Category", "Warehouse", "Reserved", "Available", "Reorder", "Supplier", "Unit cost", "Updated"]
        let head = heads.map { "<th style='width:108px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;padding:4px'>\($0)</th>" }.joined()
        let (_, view) = try await opened("<p>Hi team,</p><table width='1080' style='table-layout:fixed;width:1080px;min-width:1080px;font-size:13px'><tr>\(head)</tr>\(row(heads))</table>", page: page)
        #expect(await number("[...document.querySelectorAll('th')].filter((one) => one.scrollWidth > one.clientWidth + 1).length", in: view) == 0)
        #expect(await number("document.querySelector('.waft-table').scrollWidth / 402", in: view) > 1.5)
    }

    /// All that was changed in such a table is taken back at first, but not the size its reader wants.
    @Test func theWordsOfAWideTableGrowWithTheOthers() async throws {
        let sizes = { (size: Int) in
            var page = MailPage()
            page.textSize = size
            let (_, view) = try await self.opened(self.payslip, page: page)
            #expect(await view.run("return !!document.querySelector('.waft-table')") as? Bool == true)
            return await self.number("(([cell]) => parseFloat(getComputedStyle(cell).fontSize) * (parseFloat(cell.closest('table').style.zoom) || 1))(document.querySelectorAll('.waft-table td'))", in: view)
        }
        let (usual, large) = (try await sizes(100), try await sizes(200))
        #expect(large > usual * 1.6, "\(usual) \(large)")
    }

    /// Nor does it get another size each time the page is laid out, when no width is enough for it.
    @Test(arguments: [100, 135]) func aTableThatStaysCrowdedKeepsItsSize(size: Int) async throws {
        var page = MailPage()
        page.textSize = size
        let cell = "<td style='white-space:pre-line;border:1px solid #cccccc'>10\n20\n30</td>"
        let row = "<tr>\(String(repeating: cell, count: 14))</tr>"
        let (_, view) = try await opened("<p>Hi team,</p><table style='font-size:12px'>\(row)\(row)\(row)</table><p>\(Self.sentence)</p>", page: page)
        let at = "[...document.querySelectorAll('td')].map((one) => [getComputedStyle(one).fontSize, one.offsetWidth, one.offsetHeight].join()).join(' ')"
        let before = await view.run("return \(at)") as? String
        for _ in 0..<4 { await view.run("waft.setTextSize(\(size))") }
        #expect(await view.run("return \(at)") as? String == before)
    }

    // MARK: Wide tables

    /// The frame it scrolls in was there when the page was laid out again, which then seemed to be as narrow as a phone.
    @Test func aHeadingAboveAWideTableIsNoLargerThanOthers() async throws {
        let figures = ["2026-12-15", "上海静安寺店", "1,208", "¥ 86,420.50", "¥ 1,204.00", "¥ 71.54", "312", "896", "18.6%", "28,410", "3,126", "1,870", "¥ 24,310.20", "¥ 18,960.00", "¥ 5,350.20"]
        let cells = figures.map { "<td nowrap style='padding:6px 8px'>\($0)</td>" }.joined()
        let (_, view) = try await opened("""
        <html><body bgcolor="#f4f4f4"><table width="100%" bgcolor="#ffffff"><tr><td><p class="words" style="font-size:52px;line-height:60px">门店经营月报</p>
        <table width="1200" style="font-size:12px">\(String(repeating: "<tr>\(cells)</tr>", count: 4))</table></td></tr></table></body></html>
        """)
        let size = await number("parseFloat(getComputedStyle(document.querySelector('.words')).fontSize)", in: view)
        #expect(size > 20 && size < 30, "\(size)")
        let screens = await number("document.querySelector('.waft-table').scrollWidth / 402", in: view)
        #expect(screens > 1.1, "The table does scroll: \(screens)")
    }

    /// Some words stand in a few letters to a line at any width. The table got ever wider for them.
    @Test func aTableIsNoWiderThanItWasDesigned() async throws {
        let figures = ["2026-12-15", "上海静安寺店", "1,208", "¥ 86,420.50", "¥ 1,204.00", "¥ 71.54", "312", "896", "18.6%", "28,410", "3,126", "1,870", "¥ 24,310.20", "<div style='width:30px;white-space:normal'>a b c d e f g h</div>"]
        let cells = figures.map { "<td nowrap style='padding:6px 8px'>\($0)</td>" }.joined()
        let (_, view) = try await opened("<html><body bgcolor='#f4f4f4'><table width='1300' bgcolor='#ffffff' style='font-size:13px'>\(String(repeating: "<tr>\(cells)</tr>", count: 6))</table></body></html>")
        let screens = await number("document.querySelector('.waft-table').scrollWidth / 402", in: view)
        #expect(screens > 1.2 && screens < 2.8, "\(screens)")
    }

    /// Nobody would look for the rest of a page beside it.
    @Test func aPageWithALargePictureIsNotMovedSideways() async throws {
        let offers = [
            "Complete your collection of internationally recognised paperbacks", "Character-shaped refrigerator magnets in collectible tins",
            "Reproductions of selected newspaper strips, individually numbered", "Unconditionally refundable subscriptions for organisations",
            "Extraordinarily comfortable reading chairs, handcrafted", "Refurbished typewriters with interchangeable alphabets",
        ].map { "<td valign='top' style='font-size:14px'>\($0)</td>" }.joined()
        let (_, view) = try await opened("""
        <html><body bgcolor="#336699"><table width="640" cellpadding="4" cellspacing="0" bgcolor="#ffffff"><tr>\(offers)</tr><tr>\(offers)</tr>
        <tr><td colspan="6"><img width="600" height="240" src="\(picture(600, 240))"></td></tr></table></body></html>
        """)
        await expectThatItFits(view)
    }

    // MARK: Once more

    /// A late picture, or another width, has the page laid out again. Tables that had been drawn smaller kept
    /// widths from before, and all below them moved.
    @Test func thePageStaysAsItIsWhenItIsLaidOutAgain() async throws {
        let table = { (heads: [String], rows: [[String]]) in
            "<table width='100%' border='1' cellpadding='5' cellspacing='0' style='border-collapse:collapse;font-size:12px'><tr>\(heads.map { "<th>\($0)</th>" }.joined())</tr>\(rows.map { "<tr>\($0.map { "<td>\($0)</td>" }.joined())</tr>" }.joined())</table>"
        }
        let stores = table(["Warehouse", "On-time", "Target 95%"], [["WH-A Harbor", "97.2%", ""], ["WH-B Inland", "93.8%", ""]])
        let queues = table(["Queue", "Open", "Closed", "CSAT"], [["Billing", "142", "611", "4.6"], ["Shipping", "318", "1,204", "4.1"]])
        let (_, view) = try await opened("""
        <table width="100%" bgcolor="#dfe3e8" cellpadding="0" cellspacing="0"><tr><td align="center" style="padding:16px 4px"><table width="660" bgcolor="#ffffff" cellpadding="0" cellspacing="0"><tr><td style="padding:14px">
        <table width="100%" cellpadding="0" cellspacing="0"><tr><td width="50%" valign="top" style="padding-right:7px"><b>2. Fulfilment SLA</b>\(stores)</td><td width="50%" valign="top" style="padding-left:7px"><b>3. Support queues</b>\(queues)</td></tr></table>
        </td></tr></table></td></tr></table>
        """)
        let before = await boxes("#mail *", in: view)
        for _ in 1...3 {
            _ = await view.run("waft.setTextSize(100)")
            let now = await boxes("#mail *", in: view)
            #expect(before.count > 30 && before.count == now.count)
            for (one, other) in zip(before, now) where abs(one.minY - other.minY) > 0.1 || abs(one.width - other.width) > 0.1 || abs(one.height - other.height) > 0.1 {
                Issue.record("\(one) is at \(other)")
                break
            }
        }
    }

    /// Of the longest mail, an Android phone shows only a part, and moves the page for it. Words above that part
    /// were taken for some that touch the edge.
    @Test func thePageStaysAsItIsWhereOnlyAPartOfItIsShown() async throws {
        let (_, view) = try await opened("""
        <table width="600" bgcolor="#ffffff" cellpadding="0" cellspacing="0"><tr><td style="padding:40px 24px;font-size:16px">\(String(repeating: "<p>Good morning everybody</p>", count: 20))</td></tr></table>
        """)
        let height = "document.body.getBoundingClientRect().height"
        let before = await number(height, in: view)
        _ = await view.run("scrollTo(0, 300)")
        let place = await number("scrollY", in: view)
        #expect(place > 200)
        _ = await view.run("waft.setTextSize(100)")
        #expect(await number(height, in: view) == before)
        #expect(await number("scrollY", in: view) == place)
    }

    /// To look for one that is divided, every word was measured: a very long mail took seconds to come.
    @Test func theWordsOfALongMailAreNotMeasuredOneByOne() async throws {
        let (_, view) = try await opened(String(repeating: "<p>Good morning everybody, the minutes of the last meeting are below and the next one is on Friday</p>", count: 300))
        let measured = await view.run("""
        const [real, counted] = [Range.prototype.getClientRects, { times: 0 }];
        Range.prototype.getClientRects = function () { counted.times += 1; return real.call(this); };
        waft.setTextSize(100);
        Range.prototype.getClientRects = real;
        return counted.times;
        """) as? Int
        #expect(measured.map { $0 <= 600 } == true, "\(measured ?? -1)")
    }

    // MARK: On paper

    /// Where something red is on the first page a mail is printed on.
    private func red(onPaper html: String) async throws -> CGRect {
        let mail = MailBody(.letter(html))
        await mail.load(app)
        let page = try #require(try await PrintedMail.make(of: mail, in: app))
        defer { page.close() }
        let renderer = UIPrintPageRenderer(), width = 595, height = 842, paper = CGRect(x: 0, y: 0, width: width, height: height)
        renderer.addPrintFormatter(page.formatter, startingAtPageAt: 0)
        renderer.setValue(paper, forKey: "paperRect")
        renderer.setValue(paper, forKey: "printableRect")
        #expect(renderer.numberOfPages > 0)
        var pixels = [UInt8](repeating: 255, count: width * height * 4)
        let drawn = try #require(CGContext(
            data: &pixels, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
            space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue
        ))
        drawn.concatenate(CGAffineTransform(a: 1, b: 0, c: 0, d: -1, tx: 0, ty: paper.height))
        UIGraphicsPushContext(drawn)
        renderer.drawPage(at: 0, in: paper)
        UIGraphicsPopContext()
        return (0..<width * height).filter { pixels[$0 * 4] > 150 && pixels[$0 * 4 + 1] < 110 && pixels[$0 * 4 + 2] < 110 }
            .reduce(CGRect.null) { $0.union(CGRect(x: $1 % width, y: $1 / width, width: 1, height: 1)) }
    }

    /// The printer lays a page out for more than its paper is wide, and draws it smaller. A mail that was made to fit less left a part of it empty.
    @Test func aMailIsAsWideAsThePaper() async throws {
        let found = try await red(onPaper: statement)
        #expect(found.minX < 44 && found.maxX > 550, "\(found)")
    }

    /// Paper is no screen, and the looks of most mails are meant for one.
    @Test func aMailLooksOnPaperAsOnTheScreen() async throws {
        let found = try await red(onPaper: """
        <style>@media only screen { .band { height: 200px } } @media print { .band { display: none } }</style>
        <table class="band" width="600" cellspacing="0" bgcolor="#c00000"><tr><td>\(Self.sentence)</td></tr></table>
        """)
        #expect(found.height > 150 && found.height < 170, "\(found)")
    }

    /// All that Outlook writes asks for paper of its own: below the heading, the first page stayed empty.
    @Test func aMailStandsOnThePaperOfItsHeading() async throws {
        let (_, view) = try await opened("<style>@page Section { size: 612pt 792pt } div.Section { page: Section; text-align: right }</style><div class='Section'><p>\(Self.sentence)</p></div>")
        #expect(await view.run("return getComputedStyle(document.querySelector('.Section p')).textAlign") as? String == "right")
        let wanted = await view.run("""
        return [...document.styleSheets].flatMap((sheet) => [...sheet.cssRules]).filter((rule) => /Section/.test(rule.selectorText)).map((rule) => rule.style.getPropertyValue("page"))
        """) as? [String]
        #expect(wanted == [""], "\(wanted ?? [])")
    }

    // MARK: Links in pictures

    @Test func aTapOnAShrunkPictureOpensWhatIsSeenThere() async throws {
        let (_, view) = try await opened("""
        <table width="600" bgcolor="#ffffff"><tr><td><img usemap="#parts" width="600" height="200" src="\(picture(600, 200))"><map name="parts">
        <area shape="rect" coords="0,0,300,200" href="https://example.com/left"><area shape="rect" coords="300,0,600,200" href="https://example.com/right"></map></td></tr></table>
        """)
        let shown = try #require(await boxes("#mail img", in: view).first)
        #expect(shown.width < 410)
        let end = await number("Number(document.querySelectorAll('area')[1].coords.split(',')[2])", in: view)
        #expect(abs(end - shown.width) < 2, "\(end) of \(shown.width)")
    }

    /// The parts of the picture come along with the words around it, which another layout measures anew.
    @Test func aTapOnAPictureAmongTranslatedWordsDoesSoToo() async throws {
        let (mail, view) = try await opened("""
        <table width="600" bgcolor="#ffffff"><tr><td>Good morning everybody <img usemap="#parts" width="600" height="200" src="\(picture(600, 200))"><map name="parts">
        <area shape="rect" coords="0,0,300,200" href="https://example.com/left"><area shape="rect" coords="300,0,600,200" href="https://example.com/right"></map></td></tr></table>
        """)
        let texts = await mail.paragraphs(for: "zh-CN")
        let text = try #require(texts.first)
        await mail.place([text: text.replacing("Good morning everybody", with: "大家早上好")])
        await view.run("waft.setTextSize(100)")
        let shown = try #require(await boxes("#mail img", in: view).first { $0.width > 0 })
        let ends = await view.run("return [...document.querySelectorAll('area:last-of-type')].map((one) => Number(one.coords.split(',')[2]))") as? [Double] ?? []
        #expect(!ends.isEmpty && ends.contains { abs($0 - shown.width) < 2 } && ends.allSatisfy { $0 > shown.width - 2 }, "\(ends) of \(shown.width)")
    }

    // MARK: Never an empty page

    /// Mail can be written in any way. Where a step of the layout meets what nobody thought of, the mail is still there.
    @Test(arguments: ["Element.prototype.computedStyleMap", "Range.prototype.getClientRects", "CSS.registerProperty", "Element.prototype.closest", "CSSStyleDeclaration.prototype.getPropertyValue"], [false, true])
    func aStepThatFailsLeavesAMailThatCanBeRead(broken: String, isDark: Bool) async throws {
        let mail = MailBody(.letter("<table width='640' bgcolor='#ffffff'><tr><td class='words'>\(Self.sentence)</td></tr></table><blockquote type='cite'><p class='quoted'>Shall we meet?</p></blockquote>"))
        await mail.load(app)
        let view = MailWebView.next()
        view.configuration.userContentController.addUserScript(WKUserScript(
            source: "\(broken) = function () { throw new Error('broken'); };", injectionTime: .atDocumentStart, forMainFrameOnly: true, in: .world(name: "waft")
        ))
        var page = MailPage()
        page.isDark = isDark
        try await mail.draw(page, in: view, width: 402)
        #expect(mail.height > 30)
        #expect(await view.run("return document.querySelector('.words').offsetHeight > 10 && getComputedStyle(document.querySelector('.words')).visibility === 'visible'") as? Bool == true)
        #expect(await view.run("""
        const quoted = document.querySelector('.quoted');
        if (!quoted.offsetHeight) document.querySelector('.waft-more').click();
        return quoted.offsetHeight > 0
        """) as? Bool == true)
    }
}
