import Foundation

/// The document a mail body is shown in: its HTML (already made safe by the mail code) with our
/// style sheet, under a policy that runs no script and loads nothing but what the app hands out.
/// The values go to `mail-page.js`, which lays it out.
nonisolated struct MailPage: Encodable, Hashable {
    /// The scheme of every picture on the page; `MailPictures` answers it.
    static let pictures = "waft-picture"

    var isDark = false
    /// Designed mail turns dark as well, instead of keeping its white sheet.
    var darkens = true
    var showsRemote = false
    /// Quoted history is in view from the start.
    var opensQuotes = false
    /// Those parts of it that the reader opened, by their numbers.
    var openQuotes: [Int] = []
    /// One of two pages beside each other, the mail as it was written and its translation.
    var isBeside = false
    /// Room at both sides of a letter, which a designed mail uses.
    var bleed = 0.0
    /// In percent. The page does it itself, see `wish` in mail-fit.js.
    var textSize = 100
    /// Comes back with every message of the page.
    var id = 0
    var pictureLabel = String(localized: "图片")
    var quoteLabel = String(localized: "显示引用的内容")
    /// Our own HTML above the mail, for paper.
    var heading = ""

    /// All that `mail-page.js` asks for.
    private enum CodingKeys: String, CodingKey {
        case isDark, darkens, showsRemote, opensQuotes, openQuotes, isBeside, bleed, textSize, id, pictureLabel, quoteLabel
    }

    /// `style` is that of the page the mail was written on, and `isStandard` its kind.
    func document(_ html: String, style: String = "", isStandard: Bool = false) -> String {
        let setup = (try? JSONEncoder().encode(self)).map { String(decoding: $0, as: UTF8.self) } ?? "{}"
        return """
        \(isStandard ? "<!DOCTYPE html>" : Self.olderKind)<html style="-webkit-text-size-adjust: 100%" data-setup="\(Self.escaped(setup))"><head><meta charset="utf-8">\
        <meta http-equiv="Content-Security-Policy" content="\(Self.policy)">\
        <meta name="viewport" content="width=device-width, initial-scale=1, user-scalable=no, shrink-to-fit=no">\
        <meta name="referrer" content="no-referrer"><meta name="format-detection" content="telephone=no, date=no, address=no, email=no">\
        <style>\(Self.style)</style></head><body style="\(Self.escaped(style))">\(heading.isEmpty ? "" : "<header>\(heading)</header>")<div id="mail">\(html)</div></body></html>
        """
    }

    /// The kind of page older mail is written for: only in one like this, the pieces of a picture in the cells
    /// of a table stand close together.
    private static let olderKind = #"<!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.0 Transitional//EN" "http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd">"#
    private static let policy = "default-src 'none'; style-src 'unsafe-inline'; img-src data: \(pictures):; form-action 'none'; base-uri 'none'"
    private static let style = resource("mail-page", "css")

    /// What runs beside the mail, in a world of its own.
    static let script = "(() => {\n\"use strict\";\n"
        + ["mail-page", "mail-style", "mail-fit", "mail-dark", "mail-blocks", "mail-translate", "mail-find"].map { resource($0, "js") }.joined(separator: "\n")
        + "\nstart();\n})();"

    private static func resource(_ name: String, _ kind: String) -> String {
        guard let url = Bundle.main.url(forResource: name, withExtension: kind) else { return "" }
        return (try? String(contentsOf: url, encoding: .utf8)) ?? ""
    }

    static func escaped(_ text: String) -> String {
        text.replacing("&", with: "&amp;").replacing("<", with: "&lt;").replacing(">", with: "&gt;").replacing("\"", with: "&quot;")
    }
}
