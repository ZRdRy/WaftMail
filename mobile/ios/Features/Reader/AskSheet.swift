import SwiftUI

/// Asks the AI about a passage of a message: on a sheet, or on the page beside the letter.
struct AskSheet: View {
    private let threadId: String
    private let messageId: String?
    private let quote: String
    private let route: SheetRoute

    @Environment(AppModel.self) private var app
    @Environment(\.page) private var page
    @State private var answer: Answer
    @State private var middle: CGFloat = 90
    @State private var bottom: CGFloat = 190
    @FocusState private var isTyping: Bool

    init(threadId: String, messageId: String?, quote: String) {
        (self.threadId, self.messageId, self.quote) = (threadId, messageId, quote)
        route = .ask(threadId: threadId, messageId: messageId, quote: quote)
        // An iPhone Duo that is closed or opened makes a sheet of the page, or a page of the sheet.
        _answer = State(initialValue: AppModel.shared.router.memory(of: route) { Answer() })
    }

    var body: some View {
        if case .ask? = page {
            content(isPage: true)
                .environment(\.isOnSheet, true)
                .background { Color.sheet.ignoresSafeArea() }
                .navigationTitle("问 AI")
                .navigationBarTitleDisplayMode(.inline)
        } else {
            content(isPage: false)
                .sheetStyle()
                .presentationDetents([.height(72 + middle + bottom)])
        }
    }

    private func content(isPage: Bool) -> some View {
        VStack(spacing: 0) {
            if !isPage { SheetHeader(Text("问 AI"), onClose: close) }
            // A long answer scrolls, so that the next question stays in reach.
            ScrollView {
                VStack(spacing: 0) {
                    passage
                    if answer.phase != .none { reply }
                }
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { middle = $0 }
            }
            .scrollBounceBehavior(.basedOnSize)
            .frame(maxHeight: isPage ? .infinity : middle)
            controls
                .fixedSize(horizontal: false, vertical: true)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { bottom = $0 }
        }
        .onDisappear { if !app.router.isPresented(route) { answer.stop(app) } }
    }

    private func close() { app.router.dismiss(route) }

    private var passage: some View {
        Text(verbatim: quote)
            .font(15)
            .lineSpacing(3)
            .lineLimit(3)
            .foregroundStyle(.ink2)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .background(.wash, in: .rect(cornerRadius: 18, style: .continuous))
            .padding(.horizontal, 20)
    }

    // MARK: The answer

    private var reply: some View {
        VStack(alignment: .leading, spacing: 10) {
            if case .failed(let problem) = answer.phase {
                Text(verbatim: problem).font(15).lineSpacing(3).foregroundStyle(.danger)
            } else {
                AnswerText(text: answer.text, isWriting: answer.phase == .writing)
            }
            HStack(spacing: 16) {
                switch answer.phase {
                case .none: EmptyView()
                case .writing: action("停止", icon: "stop.fill") { answer.stop(app) }
                case .failed: action("再试一次", icon: "arrow.clockwise") { ask(answer.question) }
                case .done:
                    if !answer.text.isEmpty {
                        action("拷贝", icon: "square.on.square") {
                            UIPasteboard.general.string = answer.text
                            app.toasts.show("已拷贝", icon: "square.on.square")
                        }
                        action("写进回复", icon: "arrowshape.turn.up.left") {
                            close()
                            app.router.compose(.reply(threadId: threadId, messageId: messageId, text: answer.text))
                        }
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 24)
        .padding(.top, 16)
    }

    private func action(_ title: LocalizedStringKey, icon: String, _ run: @escaping () -> Void) -> some View {
        Button(action: run) {
            HStack(spacing: 5) {
                Image(systemName: icon).font(.system(size: 15))
                Text(title).font(14.5, .medium)
            }
            .foregroundStyle(.ink2)
            .frame(height: 32)
            .contentShape(.rect.inset(by: -6))
        }
        .buttonStyle(.pressable)
    }

    // MARK: Asking

    private var controls: some View {
        @Bindable var answer = answer
        return VStack(spacing: 0) {
            HStack(spacing: 8) {
                quick("解释", icon: "questionmark.circle", ask: "解释这段")
                quick("提炼要点", icon: "list.bullet", ask: "提炼要点")
                Spacer(minLength: 0)
            }
            .padding(EdgeInsets(top: 16, leading: 20, bottom: 0, trailing: 20))
            HStack(spacing: 6) {
                TextField(text: $answer.typed, prompt: Text("或者直接问…").foregroundStyle(.ink4)) { Text("问题") }
                    .font(16.5)
                    .focused($isTyping)
                    .submitLabel(.send)
                    .onSubmit(askTyped)
                GlassIconButton("发送", icon: "arrow.up", size: 40, isProminent: true, action: askTyped)
            }
            .padding(EdgeInsets(top: 0, leading: 18, bottom: 0, trailing: 5))
            .frame(height: 50)
            .background(.sheetCard, in: .capsule)
            .padding(EdgeInsets(top: 12, leading: 16, bottom: 0, trailing: 16))
            Toggle(isOn: $answer.sendsMessage) { Text("附上整封邮件").font(15).foregroundStyle(.ink2) }
                .tint(.toggleOn)
                .disabled(messageId == nil)
                .sensoryFeedback(.selection, trigger: answer.sendsMessage)
                .padding(EdgeInsets(top: 14, leading: 24, bottom: 10, trailing: 20))
        }
    }

    private func quick(_ title: LocalizedStringKey, icon: String, ask words: LocalizedStringResource) -> some View {
        Button { ask(String(localized: words)) } label: {
            HStack(spacing: 7) {
                Image(systemName: icon).font(.system(size: 16)).foregroundStyle(.brand)
                Text(title).font(15, .medium)
            }
            .padding(.horizontal, 16)
            .frame(height: 40)
            .background(.sheetCard, in: .capsule)
        }
        .buttonStyle(.pressable)
    }

    private func askTyped() {
        let words = answer.typed.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !words.isEmpty else { return isTyping = true }
        ask(words)
        answer.typed = ""
    }

    private func ask(_ question: String) {
        isTyping = false
        Haptic.tap()
        answer.ask(question, about: quote, messageId: answer.sendsMessage ? messageId : nil, app)
    }
}

/// What is asked, and the answer while it is being written.
@Observable private final class Answer {
    enum Phase: Equatable { case none, writing, done, failed(String) }

    var typed = ""
    /// The whole message goes along, so that the answer knows what the passage is about.
    var sendsMessage = true
    private(set) var phase = Phase.none
    private(set) var question = ""
    private(set) var text = ""
    @ObservationIgnored private var request: String?

    func ask(_ question: String, about passage: String, messageId: String?, _ app: AppModel) {
        stop(app)
        let id = UUID().uuidString
        request = id
        self.question = question
        text = ""
        withAnimation(Motion.standard) { phase = .writing }
        Task {
            do {
                let whole = try await app.core.ask(question, about: passage, messageId: messageId, requestId: id) { written in
                    Task { @MainActor in self.write(written, for: id) }
                }
                guard request == id else { return }
                request = nil
                text = whole
                withAnimation(Motion.standard) { phase = .done }
                Haptic.success()
            } catch {
                guard request == id else { return }
                request = nil
                withAnimation(Motion.standard) { phase = .failed(error.localizedDescription) }
            }
        }
    }

    /// Keeps what was written so far.
    func stop(_ app: AppModel) {
        guard let id = request else { return }
        request = nil
        withAnimation(Motion.standard) { phase = text.isEmpty ? .none : .done }
        Task { try? await app.core.cancelAI(id) }
    }

    private func write(_ written: String, for id: String) {
        // The pieces arrive in order, but each makes its own way here.
        guard request == id, written.count > text.count else { return }
        text = written
    }
}

/// Text that is still growing, with a dot that beats at its end.
private struct AnswerText: View {
    var text: String
    var isWriting: Bool

    var body: some View {
        Group {
            if isWriting {
                TimelineView(.animation(minimumInterval: 1 / 20)) { timeline in
                    let beat = 0.6 + 0.4 * cos(timeline.date.timeIntervalSinceReferenceDate * 2 * .pi / 0.9)
                    let dot = Text(Image(systemName: "circle.fill")).font(.system(size: 8)).foregroundStyle(.brand.opacity(beat))
                    Text("\(Text(verbatim: text)) \(dot)")
                }
            } else {
                Text(verbatim: text).textSelection(.enabled)
            }
        }
        .font(16.5)
        .lineSpacing(5)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(isWriting ? .updatesFrequently : [])
    }
}
