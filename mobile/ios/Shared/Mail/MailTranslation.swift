import Observation
import SwiftUI

/// The translation of one message, in place and paragraph by paragraph; if wanted, on a second page
/// beside it as well.
@Observable
final class MailTranslation {
    enum State: Equatable {
        case original
        case working
        case translated(service: String)
    }

    let mail: MailBody
    private(set) var state = State.original
    /// The language the mail is written in, when that is not the reader's own.
    private(set) var language: String?
    private(set) var target = ""
    private(set) var subject: String?

    @ObservationIgnored private var work: Task<Void, Never>?
    @ObservationIgnored private weak var pageBeside: MailBody?
    /// What came of the paragraphs so far, for pages that are drawn later.
    @ObservationIgnored private var known: [String: String?] = [:]

    init(_ mail: MailBody) { self.mail = mail }

    /// Finds out whether there is something to translate, once the body is there.
    func look(_ app: AppModel) async {
        guard language == nil, mail.phase == .ready else { return }
        guard let config = try? await app.core.translationConfig() else { return }
        target = Languages.target(config)
        let text = mail.message.subject + "\n" + mail.content.text
        guard text.count(where: \.isLetter) >= 18, let written = Languages.of(text), !Languages.isSame(written, target) else { return }
        language = written
        // Junk is not handed to anybody unasked.
        if config.autoTranslate == "always", state == .original, !mail.message.isSpam { translate(app) }
    }

    func translate(_ app: AppModel) {
        guard state == .original else { return }
        withAnimation(Motion.standard) { state = .working }
        work = Task {
            do {
                let service = try await run(app)
                withAnimation(Motion.standard) { state = .translated(service: service) }
            } catch {
                for page in pages { await page.showOriginal() }
                subject = nil
                withAnimation(Motion.standard) { state = .original }
                guard !(error is CancellationError) else { return }
                guard !app.isOffline else { return app.toasts.show(error: error) }
                Haptic.warning()
                app.toasts.show("\(error.localizedDescription)", icon: "exclamationmark.circle", seconds: 7, undoTitle: "翻译设置") {
                    app.router.visit(.settings(.translation))
                }
            }
        }
    }

    func showOriginal() {
        work?.cancel()
        subject = nil
        withAnimation(Motion.standard) { state = .original }
        Task { for page in pages { await page.showOriginal() } }
    }

    /// The page was drawn anew, as when the appearance changes: its paragraphs are found again.
    func putBack() async { await show(on: mail) }

    /// Shows the translation on a page that was just drawn, as far as it has come, and from then on
    /// all that follows.
    func show(on page: MailBody) async {
        if page !== mail { pageBeside = page }
        guard state != .original else { return }
        _ = await page.paragraphs(for: target)
        await page.place(known)
    }

    private var pages: [MailBody] { [mail, pageBeside].compactMap(\.self) }

    private func run(_ app: AppModel) async throws -> String {
        let id = mail.message.id
        // It may have been chosen anew since the mail was opened.
        target = Languages.target(try await app.core.translationConfig())
        async let title = translatedSubject(app)
        known = [:]
        let paragraphs = await mail.paragraphs(for: target)
        if let pageBeside { _ = await pageBeside.paragraphs(for: target) }
        var service = ""
        for start in stride(from: 0, to: paragraphs.count, by: 30) {
            let batch = Array(paragraphs[start..<min(start + 30, paragraphs.count)])
            let answer = try await app.core.translate(TranslateSegmentsRequest(messageId: id, targetLang: target, segments: batch, forceRefresh: false))
            try Task.checkCancellation()
            var found: [String: String?] = [:]
            for (number, paragraph) in batch.enumerated() {
                found.updateValue(number < answer.translations.count ? answer.translations[number] : nil, forKey: paragraph)
            }
            known.merge(found) { $1 }
            for page in pages { await page.place(found) }
            service = CoreText.localized(answer.providerLabel)
        }
        subject = await title
        return service
    }

    private func translatedSubject(_ app: AppModel) async -> String? {
        let message = mail.message
        guard !message.subject.isEmpty else { return nil }
        let request = TranslateSegmentsRequest(messageId: "\(message.threadId):subject", targetLang: target, segments: [message.subject], forceRefresh: false)
        let text = try? await app.core.translate(request).translations.first?.flatMap(\.self)
        return text?.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}
