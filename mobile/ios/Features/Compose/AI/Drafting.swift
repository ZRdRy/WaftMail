import SwiftUI

/// The AI writing into the message: word by word, with the versions it wrote before and the
/// writer's own text among them.
@Observable
final class Drafting {
    /// How a version is written again.
    enum Revision: String { case different, shorter, longer }

    private enum Job {
        /// An answer to the mail that is replied to.
        case reply(AiReplyRequest)
        /// What the writer asked for in their own words.
        case write(String)
    }

    private struct Answer {
        var text: RichText
        var subject: String?
    }

    private(set) var isWriting = false
    private(set) var problem: AIProblem?
    private(set) var versions: [RichText] = []
    /// The version on screen.
    private(set) var current = 0

    /// The text the AI is writing over. It is what gets kept, until the AI is done.
    @ObservationIgnored private(set) var replaced: RichText?

    /// The bar with the versions is there.
    var isShown: Bool { isWriting || problem != nil || !versions.isEmpty }

    @ObservationIgnored private unowned let model: ComposeModel
    @ObservationIgnored private var job: Job?
    @ObservationIgnored private var lastRevision: Revision?
    @ObservationIgnored private var requestId: String?
    @ObservationIgnored private var typed: TypedText?

    init(model: ComposeModel) { self.model = model }

    // MARK: Asking

    func reply(to message: MessageDetail, all: Bool, intent: AiReplyPreset, tone: AiReplyPreset?, instruction: String) {
        job = .reply(AiReplyRequest(
            threadId: message.threadId, intent: intent.id, tone: tone?.id ?? "", customInstruction: instruction,
            intentPrompt: intent.prompt, tonePrompt: tone?.prompt ?? "", guidance: (model.app.settings.aiReply ?? .standard).guidance,
            audience: all ? model.everyone.map { $0.name.isEmpty ? $0.email : "\($0.name) <\($0.email)>" } : [], previousVersion: "", revision: ""))
        run(nil)
    }

    /// Writes what the writer describes, or changes the text that is there as they describe.
    func write(_ instruction: String) {
        job = .write(instruction)
        run(nil)
    }

    func redo(_ revision: Revision) { run(revision) }

    func retry() { run(lastRevision) }

    /// Ends the writing. What is there by then stays, and the text before is one step back.
    func stop() {
        guard let requestId else { return }
        self.requestId = nil
        typed?.stop()
        let core = model.core
        Task { try? await core.cancelAI(requestId) }
        finish(with: model.editor.isBlank ? nil : model.editor.text)
    }

    /// The page closes. A text the AI was still writing over comes back.
    func leave() {
        guard isWriting else { return }
        let replaced = replaced
        stop()
        guard let replaced, !replaced.isBlank else { return }
        model.editor.replace(with: replaced)
        accept()
    }

    /// Back from there, it can be tried again.
    func openSettings() {
        problem?.needsSettings = false
        model.visit(.settings(.ai))
    }

    /// The bar goes; the version on screen is the message's text.
    func accept() { (versions, current, problem) = ([], 0, nil) }

    func show(version index: Int) {
        guard versions.indices.contains(index), !isWriting else { return }
        rememberText()
        current = index
        model.editor.replace(with: versions[index])
    }

    // MARK: Writing

    private func run(_ revision: Revision?) {
        guard let job, !isWriting else { return }
        lastRevision = revision
        problem = nil
        rememberText()
        let id = UUID().uuidString
        // The message stays until the answer has ended, even if its page closes before.
        let model = model
        let before = model.editor.text
        replaced = before
        requestId = id
        isWriting = true
        model.keyboard.hide()
        model.editor.isLocked = true
        model.editor.history.willChange(.command, at: 0)
        let typed = TypedText { model.editor.show(RichText(plain: $0), caret: nil) }
        self.typed = typed
        Task {
            do {
                let answer = try await answer(job, revision, id) { typed.text = $0 }
                await typed.finish()
                guard requestId == id else { return }
                requestId = nil
                finish(with: answer.text, subject: answer.subject)
            } catch {
                guard requestId == id else { return }
                requestId = nil
                typed.stop()
                model.editor.show(before, caret: nil)
                finish(with: nil)
                problem = AIProblem(error)
            }
        }
    }

    private func answer(_ job: Job, _ revision: Revision?, _ id: String, _ partial: @escaping (String) -> Void) async throws -> Answer {
        let core = model.core
        let text = model.editor.text
        switch job {
        case .reply(var request):
            if let revision { (request.previousVersion, request.revision) = (text.plainText, revision.rawValue) }
            let answer = try await AIStream.follow(partial) { [request] in try await core.writeReply(request, requestId: id, partial: $0) }
            return Answer(text: RichTextReader.read(HTMLCleaner.editor.clean(answer.htmlBody)))
        case .write(let instruction):
            let action: (id: String, instruction: String) = switch revision {
            case .shorter: ("shorter", "")
            case .longer: ("longer", "")
            case .different: ("custom", "\(instruction)\n\(String(localized: "换一种写法，要和现在这一版明显不同。"))")
            case nil: ("custom", instruction)
            }
            let plain = HTMLText.trimmed(text.plainText)
            let request = AiPolishRequest(
                subject: model.subject, draftHtml: plain.isEmpty ? "" : text.html, draftText: plain, action: action.id,
                customInstruction: action.instruction, tone: "professional")
            let answer = try await AIStream.follow({ partial(AIStream.readable($0)) }) { try await core.polish(request, requestId: id, partial: $0) }
            return Answer(text: RichTextReader.read(HTMLCleaner.editor.clean(answer.revisedHtml)), subject: answer.revisedSubject)
        }
    }

    private func finish(with text: RichText?, subject: String? = nil) {
        if let text {
            model.editor.show(text, caret: nil)
            if versions.last != text { versions.append(text) }
            current = versions.count - 1
            if let subject, HTMLText.trimmed(model.subject).isEmpty { model.subject = subject }
        }
        (typed, replaced) = (nil, nil)
        isWriting = false
        model.editor.isLocked = false
        model.editor.changed()
    }

    /// Keeps the text on screen as a version, with what its writer changed in it.
    private func rememberText() {
        let text = model.editor.text
        guard !text.isBlank else { return }
        if versions.indices.contains(current) {
            versions[current] = text
        } else {
            versions = [text]
            current = 0
        }
    }
}
