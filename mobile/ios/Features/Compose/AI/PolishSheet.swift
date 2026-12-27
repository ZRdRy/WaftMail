import SwiftUI

/// The AI's version of the text next to the writer's own. Nothing changes in the message until it
/// is taken over.
struct PolishSheet: View {
    var polish: Polish
    @State private var model: ComposeModel?

    init(polish: Polish, draftId: String) {
        self.polish = polish
        _model = State(initialValue: ComposeDesk.shared.openMessage(draftId))
    }

    var body: some View { if let model { PolishPage(model: model, polish: polish) } }
}

private struct PolishPage: View {
    var model: ComposeModel
    var polish: Polish
    @State private var version = PolishedText()
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(Text(polish.name))
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    heading("改好的")
                    new.padding(.bottom, 18)
                    heading("原来的")
                    Text(verbatim: model.editor.text.plainText).font(16).lineSpacing(6).foregroundStyle(.ink3).textSelection(.enabled)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 22)
                .padding(.bottom, 12)
            }
            footer
        }
        .sheetStyle()
        .presentationDetents([.height(640), .large])
        .onAppear { version.start(polish, model) }
        .onDisappear { version.stop(model) }
    }

    private func heading(_ text: LocalizedStringKey) -> some View {
        Text(text).font(13).foregroundStyle(.ink3).padding(.bottom, 5).accessibilityAddTraits(.isHeader)
    }

    @ViewBuilder private var new: some View {
        if let problem = version.problem {
            VStack(alignment: .leading, spacing: 12) {
                Text(verbatim: problem.text).font(15).foregroundStyle(.ink2)
                Button(problem.needsSettings ? "去设置" : "重试") {
                    if problem.needsSettings { version.openSettings(app) } else { version.start(polish, model) }
                }
                .font(15, .semibold)
                .foregroundStyle(.brandText)
                .buttonStyle(.pressable)
            }
            .padding(.vertical, 6)
        } else {
            if let subject = version.subject, !subject.isEmpty, subject != model.subject {
                Text(plain: "建议主题：\(subject)").font(14, .medium).padding(.horizontal, 12).padding(.vertical, 6)
                    .background(.wash, in: .rect(cornerRadius: 12, style: .continuous)).padding(.bottom, 8)
            }
            EditorView(editor: version.editor)
                .overlay(alignment: .topLeading) { if version.isWriting { WritingDot(editor: version.editor) } }
                .frame(minHeight: 50, alignment: .top)
        }
    }

    private var footer: some View {
        HStack(spacing: 8) {
            Button("再来一版") { version.start(polish, model, again: true) }.buttonStyle(.wide(.soft))
            Button("追加") { take(appending: true) }.buttonStyle(.wide(.soft))
            Button("替换") { take(appending: false) }.buttonStyle(.wide())
        }
        .lineLimit(1)
        .minimumScaleFactor(0.7)
        .disabled(version.isWriting || version.problem != nil)
        .padding(EdgeInsets(top: 10, leading: 16, bottom: 12, trailing: 16))
    }

    private func take(appending: Bool) {
        let old = (text: model.editor.text, subject: model.subject)
        var text = version.result
        if appending { text = RichText(lines: old.text.trimmingEnd.lines + [RichLine()] + text.lines) }
        model.editor.replace(with: text)
        if let subject = version.subject, !subject.isEmpty, !appending { model.subject = subject }
        dismiss()
        app.toasts.show(appending ? "已追加到正文" : "已替换正文", icon: "sparkles") {
            model.editor.replace(with: old.text)
            model.subject = old.subject
        }
    }
}

/// One text being rewritten, shown while it is written.
@Observable
private final class PolishedText {
    let editor: Editor
    private(set) var isWriting = false
    private(set) var problem: AIProblem?
    @ObservationIgnored private(set) var result = RichText()
    private(set) var subject: String?
    @ObservationIgnored private var requestId: String?
    @ObservationIgnored private var typed: TypedText?

    init() {
        editor = Editor(zoom: 16.0 / 17)
        editor.isLocked = true
    }

    func start(_ polish: Polish, _ model: ComposeModel, again: Bool = false) {
        guard !isWriting else { return }
        let id = UUID().uuidString, core = model.core, text = model.editor.text
        (requestId, problem, subject, isWriting) = (id, nil, nil, true)
        editor.show(RichText(), caret: nil)
        let typed = TypedText { [editor] in editor.show(RichText(plain: $0), caret: nil) }
        self.typed = typed
        let request = AiPolishRequest(
            subject: model.subject, draftHtml: text.html, draftText: HTMLText.trimmed(text.plainText), action: polish.rawValue,
            customInstruction: again ? String(localized: "再换个说法润色") : "", tone: "professional")
        Task {
            do {
                let answer = try await AIStream.follow({ typed.text = AIStream.readable($0) }) {
                    try await core.polish(request, requestId: id, partial: $0)
                }
                await typed.finish()
                guard requestId == id else { return }
                result = RichTextReader.read(HTMLCleaner.editor.clean(answer.revisedHtml))
                subject = answer.revisedSubject
                editor.show(result, caret: nil)
            } catch {
                guard requestId == id else { return }
                typed.stop()
                problem = AIProblem(error)
            }
            (requestId, isWriting) = (nil, false)
        }
    }

    /// Back from there, it can be tried again.
    func openSettings(_ app: AppModel) {
        problem?.needsSettings = false
        app.router.visit(.settings(.ai))
    }

    func stop(_ model: ComposeModel) {
        typed?.stop()
        guard let requestId else { return }
        self.requestId = nil
        let core = model.core
        Task { try? await core.cancelAI(requestId) }
    }
}
