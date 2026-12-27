import NaturalLanguage
import SwiftUI

/// The translation of a few words selected in a mail.
struct SentenceSheet: View {
    let text: String
    let messageId: String
    /// The language to translate into; without one, the language chosen in the settings.
    var language: String?

    private enum Answer {
        case waiting
        case text(String, service: String)
        case failed(String)
    }

    @Environment(AppModel.self) private var app
    @Environment(\.presentedId) private var id
    @Environment(\.dismiss) private var dismiss
    @State private var target = ""
    @State private var answer = Answer.waiting

    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(Text(Words.translation)) { dismiss() }
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    if let written = Languages.name(Languages.of(text)) {
                        Text(verbatim: written).font(13).foregroundStyle(.ink3).padding(.bottom, 4)
                    }
                    Text(verbatim: text).font(17).lineSpacing(5).foregroundStyle(.ink2)
                    Rectangle().fill(.hairline).frame(height: 1).padding(.vertical, 16)
                    result
                }
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 24)
                .padding(.bottom, 14)
            }
            .scrollBounceBehavior(.basedOnSize)
            SheetFooter {
                Button("拷贝译文") {
                    guard case .text(let text, _) = answer else { return }
                    UIPasteboard.general.string = text
                    app.toasts.show("已拷贝译文")
                    dismiss()
                }
                .buttonStyle(.wide(.soft))
                .disabled(!isDone)
            }
        }
        .sheetStyle()
        .presentationDetents([.medium, .large])
        // Again when the settings that were opened from here are closed: it may work now.
        .task(id: isInFront) { if isInFront, !isDone { await translate() } }
    }

    private var isInFront: Bool { app.router.above(id) == nil }

    private var isDone: Bool { if case .text = answer { true } else { false } }

    @ViewBuilder private var result: some View {
        switch answer {
        case .waiting:
            ProgressView().frame(maxWidth: .infinity, minHeight: 60)
        case .text(let text, let service):
            Text(verbatim: [Languages.name(target), service].compactMap(\.self).joined(separator: " · "))
                .font(13).foregroundStyle(.ink3).padding(.bottom, 4)
            Text(verbatim: text).font(17).lineSpacing(5).foregroundStyle(.ink)
        case .failed(let reason):
            Text(verbatim: reason).font(15).foregroundStyle(.ink2)
            HStack(spacing: 24) {
                Button("重试") { Task { await translate() } }
                if !app.isOffline { Button("翻译设置") { app.router.visit(.settings(.translation)) } }
            }
            .font(15, .semibold)
            .foregroundStyle(.brandText)
            .buttonStyle(.pressable)
            .frame(minHeight: 44)
        }
    }

    private func translate() async {
        answer = .waiting
        do {
            if let language {
                target = language
            } else {
                target = Languages.target(try await app.core.translationConfig())
            }
            let request = TranslateSegmentsRequest(messageId: messageId, targetLang: target, segments: [text], forceRefresh: false)
            let response = try await app.core.translate(request)
            guard let text = response.translations.first?.flatMap(\.self), !text.isEmpty else { throw CoreError(message: String(localized: "翻译失败，请重试")) }
            answer = .text(text, service: CoreText.localized(response.providerLabel))
        } catch is CancellationError {
        } catch {
            answer = .failed(error.localizedDescription)
        }
    }
}

/// Which language a text is in, and which one the reader reads.
nonisolated enum Languages {
    /// The language of a text as a code like `en` or `zh-Hans`, if it is clear enough.
    static func of(_ text: String) -> String? {
        let recognizer = NLLanguageRecognizer()
        recognizer.processString(String(text.prefix(4000)))
        guard let best = recognizer.languageHypotheses(withMaximum: 1).first, best.value > 0.5 else { return nil }
        return best.key == .undetermined ? nil : best.key.rawValue
    }

    /// "英文", "简体中文", in the language of the interface.
    static func name(_ code: String?) -> String? {
        guard var code, !code.isEmpty else { return nil }
        // The mail code names Chinese by its places.
        if code.hasPrefix("zh-") { code = ["zh-TW", "zh-HK", "zh-MO", "zh-Hant"].contains(code) ? "zh-Hant" : "zh-Hans" }
        guard let name = Locale(identifier: Launch.language).localizedString(forIdentifier: code) else { return nil }
        // What is written, not spoken.
        if name.hasSuffix("语") { return name.dropLast() + "文" }
        return name.hasSuffix("語") && Launch.language.hasPrefix("zh") ? name.dropLast() + "文" : name
    }

    static func isSame(_ one: String, _ other: String) -> Bool {
        let codes = [one, other].map { Locale.Language(identifier: $0).languageCode?.identifier ?? $0 }
        return codes[0] == codes[1]
    }

    /// The language mail is translated into: the one chosen in the settings, else the interface's.
    @MainActor static func target(_ config: TranslationConfig) -> String {
        ["", "auto"].contains(config.targetLanguage) ? Launch.language : config.targetLanguage
    }
}
