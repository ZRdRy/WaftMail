import SwiftUI

/// Opens the links of a mail, after the mail code has had a look at where they lead.
enum MailLinks {
    static func open(_ address: String, words: String, in message: MessageDetail, app: AppModel) {
        guard let url = URL(string: address), let scheme = url.scheme?.lowercased() else {
            return app.toasts.show("链接地址无效", icon: "exclamationmark.circle")
        }
        if scheme == "mailto" {
            guard let letter = Letter(url) else { return }
            return app.router.compose(.new(to: letter.people, subject: letter.subject, text: letter.text, from: message.accountId))
        }
        guard scheme == "http" || scheme == "https" else { return }
        app.attempt {
            guard let warning = try await app.core.linkWarning(messageId: message.id, url: address, display: words) else {
                return UIApplication.shared.open(url)
            }
            let host = (try? await app.core.linkPreview(address))?.host ?? url.host() ?? address
            Haptic.warning()
            app.toasts.ask(Question(
                title: "打开这个链接？", text: "\(CoreText.localized(warning))\n\n目标网站：\(host)", confirm: "继续打开", isDestructive: true
            ) { UIApplication.shared.open(url) })
        }
    }

    /// What a link such as `mailto:ana@example.com?subject=…` wants written. It may only fill in
    /// what the reader then sees: whoever else it names, or a file it would attach, is left out.
    nonisolated struct Letter: Equatable {
        var people: [String] = []
        var subject = ""
        var text = ""

        init?(_ url: URL) {
            guard url.scheme?.lowercased() == "mailto", let parts = URLComponents(url: url, resolvingAgainstBaseURL: false) else { return nil }
            func values(_ name: String) -> [String] {
                (parts.queryItems ?? []).filter { $0.name.caseInsensitiveCompare(name) == .orderedSame }.compactMap(\.value)
            }
            people = ([parts.path] + values("to"))
                .flatMap { $0.split(separator: ",") }
                .map { $0.trimmingCharacters(in: .whitespaces) }
                .filter { !$0.isEmpty }
            subject = values("subject").first ?? ""
            text = values("body").first?.replacingOccurrences(of: "\r\n", with: "\n") ?? ""
        }
    }
}
