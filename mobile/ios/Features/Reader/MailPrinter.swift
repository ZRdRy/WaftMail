import SwiftUI

/// Prints a message, or keeps it as a PDF. On paper a mail is always light, with who wrote it, to
/// whom and when above it.
enum MailPrinter {
    static func print(_ mail: MailBody, in app: AppModel) {
        app.attempt {
            guard let page = try await PrintedMail.make(of: mail, in: app) else { throw CoreError(message: String(localized: "这封邮件暂时无法打印，请重试")) }
            let printer = UIPrintInteractionController.shared
            let info = UIPrintInfo.printInfo()
            info.outputType = .general
            info.jobName = mail.message.subject.isEmpty ? String(localized: Words.oneMessage) : mail.message.subject
            printer.printInfo = info
            printer.printFormatter = page.formatter
            // The page is drawn as it prints: it stays until the panel is done with it.
            printer.present(animated: true) { _, _, _ in page.close() }
        }
    }
}

/// A mail laid out for paper, out of sight.
final class PrintedMail {
    private static let margin: CGFloat = 40
    /// A4 between its margins; other papers are laid out again by the printer. A page is wider by a quarter
    /// than what it is printed on, and drawn smaller by as much.
    private static let width = (595 - margin * 2) * 1.25

    let web: MailWebView

    private init(_ web: MailWebView) { self.web = web }

    static func make(of mail: MailBody, in app: AppModel) async throws -> PrintedMail? {
        guard let window = UIApplication.shared.connectedScenes.compactMap({ ($0 as? UIWindowScene)?.keyWindow }).first else { return nil }
        let copy = MailBody(mail.message)
        await copy.load(app)
        guard copy.phase == .ready else { return nil }
        if mail.showsPictures { copy.showPictures() }
        let web = MailWebView.next()
        web.frame = CGRect(x: -width - 100, y: 0, width: width, height: 800)
        window.insertSubview(web, at: 0)
        web.show(MailPage(darkens: false, showsRemote: mail.showsPictures, opensQuotes: true, heading: heading(of: mail.message, in: app)), of: copy)
        let page = PrintedMail(web)
        do {
            for _ in 0..<200 where !copy.isDrawn { try await Task.sleep(for: .milliseconds(30)) }
            await web.waitForPictures()
        } catch {
            page.close()
            throw error
        }
        guard copy.isDrawn else {
            page.close()
            return nil
        }
        return page
    }

    var formatter: UIViewPrintFormatter {
        let formatter = web.viewPrintFormatter()
        formatter.perPageContentInsets = UIEdgeInsets(top: Self.margin, left: Self.margin, bottom: Self.margin, right: Self.margin)
        return formatter
    }

    func close() {
        web.close()
        web.removeFromSuperview()
    }

    private static func heading(of message: MessageDetail, in app: AppModel) -> String {
        func words(_ person: Participant) -> String { person.name.isEmpty ? person.email : "\(person.name) <\(person.email)>" }
        let separator = String(localized: "、", comment: "Between names")
        var facts = [(String(localized: "发件人"), words(message.from))]
        if !message.to.isEmpty { facts.append((String(localized: "收件人"), message.to.map(words).joined(separator: separator))) }
        if !message.cc.isEmpty { facts.append((String(localized: "抄送"), message.cc.map(words).joined(separator: separator))) }
        facts.append((String(localized: "时间"), MailExport.date(of: message)))
        let subject = message.subject.orNoSubject
        return "<h1>\(MailPage.escaped(subject))</h1>"
            + facts.map { "<div><b>\(MailPage.escaped($0.0))</b><span>\(MailPage.escaped($0.1))</span></div>" }.joined()
    }
}
