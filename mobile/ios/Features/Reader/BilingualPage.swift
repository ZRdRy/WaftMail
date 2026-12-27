import SwiftUI

/// 双语对照: a message as it was written on the left page, its translation on the right one. Where
/// there is room for only one, as on a display that is folded up, the reader goes from one to the
/// other.
struct BilingualPage: View {
    let ref: ThreadRef
    let messageId: String
    @Environment(AppModel.self) private var app
    @State private var pair: BilingualPair?

    var body: some View {
        NavigationStack {
            ZStack { if let pair { BilingualPages(pair: pair) } }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background { Color.paper.ignoresSafeArea() }
                .toolbarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("关闭", systemImage: "xmark") { app.router.dismiss() }.tint(.ink).keyboardShortcut(.cancelAction)
                    }
                }
                .knowsItsBars()
        }
        .accessibilityAction(.escape) { app.router.dismiss() }
        .onAppear(perform: open)
    }

    /// The conversation is the one of the page below. Its letter stays translated, if it was not yet.
    private func open() {
        guard pair == nil else { return }
        let conversation = app.router.memory(of: .thread(ref)) { Reading(ref) }.conversation
        guard let message = conversation.messages.first(where: { $0.id == messageId }) else { return app.router.dismiss() }
        let translation = conversation.translation(of: message)
        pair = BilingualPair(translation)
        translation.translate(app)
    }
}

private struct BilingualPages: View {
    let pair: BilingualPair
    @Environment(AppModel.self) private var app
    @Environment(\.barEdge) private var barEdge
    /// Which one is in view where there is only room for one.
    @State private var showsOriginal = false
    /// One of them takes its time: what is there is shown.
    @State private var isLate = false

    private var translation: MailTranslation { pair.translation }
    private var message: MessageDetail { translation.mail.message }
    private var hasFailed: Bool { translation.state == .original }

    var body: some View {
        GeometryReader { page in
            let plan = BilingualPlan(page.size, fold: page.fold)
            // One page that scrolls has both of them: nothing has to be kept in step.
            ScrollView {
                VStack(spacing: 0) {
                    row(plan) { originalLabel } translated: { translatedLabel }
                    row(plan) { title(message.subject.orNoSubject) } translated: { translatedTitle }.padding(.top, 4)
                    row(plan) { MailBodyView(message: message, content: pair.original, bleed: 10) } translated: { translatedBody }
                        .padding(.top, 16)
                        .opacity(pair.isReady || isLate ? 1 : 0)
                        .animation(.easeOut(duration: 0.2), value: pair.isReady || isLate)
                }
                .padding(.top, barEdge == nil ? 4 : 20)
                .padding(.bottom, 40)
            }
            .safeAreaBar(edge: .top, spacing: 0) { if !plan.isPair { choice } }
        }
        .task(id: pair.shape) { await pair.settle() }
        .task {
            try? await Task.sleep(for: .milliseconds(700))
            isLate = true
        }
    }

    private func row(
        _ plan: BilingualPlan, @ViewBuilder original: () -> some View, @ViewBuilder translated: () -> some View
    ) -> some View {
        Beside(plan: plan) {
            half(original(), isShown: plan.isPair || showsOriginal)
            half(translated(), isShown: plan.isPair || !showsOriginal)
        }
    }

    private func half(_ content: some View, isShown: Bool) -> some View {
        content
            .frame(maxWidth: .infinity, alignment: .topLeading)
            .opacity(isShown ? 1 : 0)
            .allowsHitTesting(isShown)
            .accessibilityHidden(!isShown)
    }

    private var choice: some View {
        Picker(selection: $showsOriginal) {
            Text("原文").tag(true)
            Text("译文").tag(false)
        } label: {
            Text("语言")
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .frame(maxWidth: 360)
        .padding(.horizontal, 20)
        .padding(.vertical, 8)
    }

    // MARK: What stands above them

    private var originalLabel: some View {
        label(Text(plain: "原文 · \(Languages.name(translation.language) ?? "")"))
    }

    private var translatedLabel: some View {
        HStack(spacing: 10) {
            switch translation.state {
            case .original: label(Text(plain: "译文 · \(target)"))
            case .translated(let service): label(Text(plain: "译文 · \(target) · \(service)"))
            case .working:
                label(Text("正在翻译…"))
                Spacer(minLength: 0)
                Button(action: stop) { Text("停止").font(14, .semibold).foregroundStyle(.brandText).contentShape(.rect.inset(by: -13)) }
                    .buttonStyle(.pressable)
            }
        }
    }

    private var target: String { Languages.name(translation.target) ?? "" }

    private func label(_ text: Text) -> some View { text.font(13.5).foregroundStyle(.ink3).frame(minHeight: 28, alignment: .leading) }

    private func title(_ text: String) -> some View {
        Text(verbatim: text).font(22, .bold).lineSpacing(2).textSelection(.enabled).accessibilityAddTraits(.isHeader)
    }

    private var translatedTitle: some View {
        title(translation.subject ?? message.subject.orNoSubject)
            .redacted(reason: translation.state == .working && translation.subject == nil ? .placeholder : [])
    }

    // MARK: The translation

    private var translatedBody: some View {
        ZStack(alignment: .top) {
            MailBodyView(message: message, content: pair.translated, bleed: 10).opacity(hasFailed ? 0 : 1).accessibilityHidden(hasFailed)
            if hasFailed { failure }
        }
    }

    /// Why it failed says the note that comes with it, as in the letter.
    private var failure: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(app.isOffline ? "连上网络后就能翻译。" : "这封邮件没有翻译出来。").font(15).foregroundStyle(.ink2)
            Button { translation.translate(app) } label: {
                Text("重试").font(15, .semibold).foregroundStyle(.brandText).frame(minHeight: 44).contentShape(.rect)
            }
            .buttonStyle(.pressable)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// Without a translation there is nothing to compare. It ends when the page is out of sight.
    private func stop() {
        app.router.dismiss()
        Task {
            try? await Task.sleep(for: .milliseconds(450))
            translation.showOriginal()
        }
    }
}
