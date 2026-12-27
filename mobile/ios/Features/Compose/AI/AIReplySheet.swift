import SwiftUI

/// Choosing what an answer should say. The AI then writes it into a new message.
struct AIReplySheet: View {
    var threadId: String
    var messageId: String?

    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var answer = Answer()
    @State private var toAll = false
    @State private var toneId = ""
    @State private var wish = ""
    @FocusState private var isTyping: Bool

    /// Who the answer would go to.
    private struct Answer: Equatable {
        var name = ""
        var hasOthers = false
    }

    private var settings: AiReplySettings { app.settings.aiReply ?? .standard }
    private var tone: AiReplyPreset? {
        func tone(_ id: String) -> AiReplyPreset? { settings.tones.first { $0.id == id } }
        return tone(toneId) ?? tone(settings.defaultTone) ?? settings.tones.first
    }

    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(Text("AI 回复")) {
                if app.aiEnabled {
                    GlassIconButton("快捷回复设置", icon: "slider.horizontal.3") { app.router.visit(.settings(.aiReply)) }
                }
            }
            if app.aiEnabled { choices } else { setup }
        }
        .fittedSheet()
        .task { await load() }
    }

    // MARK: Choosing

    private var choices: some View {
        VStack(spacing: 0) {
            recipient
            if settings.tones.count > 1 { tones.padding(.horizontal, 16) }
            LazyVGrid(columns: [GridItem(spacing: 10), GridItem()], spacing: 10) {
                ForEach(settings.quickReplies) { preset in
                    Button { write(preset) } label: { card(preset) }.buttonStyle(.pressable(0.97))
                }
            }
            .padding(EdgeInsets(top: 14, leading: 16, bottom: 2, trailing: 16))
            input
        }
    }

    private var recipient: some View {
        HStack(spacing: 7) {
            Text("回复给").foregroundStyle(.ink2)
            Text(verbatim: answer.name).fontWeight(.semibold).lineLimit(1).truncationMode(.middle)
            Spacer(minLength: 8)
            if answer.hasOthers { Toggle("回复全部", isOn: $toAll).tint(.toggleOn).foregroundStyle(.ink2).fixedSize() }
        }
        .font(15)
        .frame(minHeight: 31)
        .padding(EdgeInsets(top: 0, leading: 24, bottom: 14, trailing: 24))
    }

    @ViewBuilder private var tones: some View {
        let selection = Binding { tone?.id ?? "" } set: { toneId = $0 }
        let picker = Picker("语气", selection: selection) {
            ForEach(settings.tones) { Text(verbatim: $0.label).tag($0.id) }
        }
        // More than these do not fit side by side.
        if settings.tones.count <= 4 { picker.pickerStyle(.segmented) } else { picker.pickerStyle(.menu) }
    }

    private func card(_ preset: AiReplyPreset) -> some View {
        HStack(spacing: 11) {
            Image(systemName: Self.icons[preset.id] ?? "text.bubble").font(.system(size: 20)).foregroundStyle(.brand).frame(width: 24)
                .accessibilityHidden(true)
            Text(verbatim: preset.label).font(16.5, .medium).lineLimit(2).minimumScaleFactor(0.8).multilineTextAlignment(.leading)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 17)
        .frame(maxWidth: .infinity, minHeight: 66)
        .background(.sheetCard, in: .rect(cornerRadius: 22, style: .continuous))
    }

    private static let icons = ["confirm": "checkmark.circle", "followup": "questionmark.circle", "thanks": "heart", "decline": "hand.raised"]

    private var input: some View {
        HStack(spacing: 8) {
            TextField("或者说说你的意思：周四上午给他", text: $wish).font(16.5).focused($isTyping).submitLabel(.go).onSubmit(writeWish)
            Button(action: writeWish) {
                Image(systemName: "arrow.up").font(.system(size: 17, weight: .medium)).foregroundStyle(.white)
                    .frame(width: 40, height: 40).background(.brand, in: .circle).contentShape(.rect.inset(by: -4))
            }
            .buttonStyle(.pressable)
            .accessibilityLabel("生成")
        }
        .padding(.leading, 18)
        .padding(.trailing, 5)
        .frame(minHeight: 50)
        .background(.sheetCard, in: .capsule)
        .padding(EdgeInsets(top: 12, leading: 16, bottom: 12, trailing: 16))
    }

    private var setup: some View {
        VStack(spacing: 18) {
            Text("先选一个 AI 服务，填好密钥就能用。也可以连自己电脑上的模型。").font(15).lineSpacing(3).foregroundStyle(.ink2)
                .balanced().padding(.horizontal, 12)
            Button("去设置") { app.router.visit(.settings(.ai)) }.buttonStyle(.wide())
        }
        .padding(EdgeInsets(top: 0, leading: 16, bottom: 16, trailing: 16))
    }

    // MARK: Going on

    private func writeWish() {
        let wish = HTMLText.trimmed(wish)
        guard !wish.isEmpty else { return isTyping = true }
        write(AiReplyPreset(id: "custom", label: "", prompt: ""), instruction: wish)
    }

    private func write(_ intent: AiReplyPreset, instruction: String = "") {
        Haptic.tick()
        let tone = tone
        if let tone, tone.id != settings.defaultTone {
            // The next answer starts with the same tone.
            var changed = settings
            changed.defaultTone = tone.id
            app.updateSettings { $0.aiReply = changed }
        }
        app.router.dismiss()
        app.router.compose(.aiReply(
            threadId: threadId, messageId: messageId, all: toAll && answer.hasOthers, intent: intent, tone: tone, instruction: instruction))
    }

    private func load() async {
        guard let messages = try? await app.core.thread(threadId)?.messages,
              let message = messages.first(where: { $0.id == messageId }) ?? ReplyFields.latest(of: messages) else { return }
        let own = app.account(message.accountId)?.email ?? ""
        let others = app.accounts.map(\.email).filter { $0 != own }
        let reply = ReplyFields(to: message, mode: .reply, own: own, others: others)
        let all = ReplyFields(to: message, mode: .replyAll, own: own, others: others)
        let first = reply.to.first ?? message.from.email
        let person = messages.flatMap { [$0.from] + $0.to + $0.cc }.first { ReplyFields.key($0.email) == ReplyFields.key(first) }
        answer = Answer(name: person?.displayName ?? first, hasOthers: all.to.count + all.cc.count > reply.to.count + reply.cc.count)
    }
}
