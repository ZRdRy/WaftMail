import SwiftUI

/// One message of a conversation: a line while it is folded, else all of it.
struct MessageView: View {
    @Environment(AppModel.self) private var app
    let conversation: Conversation
    let message: MessageDetail
    /// Set on the latest message of a mailing list.
    var list: MailingList?
    var actions: ReaderActions

    @State private var showsDetails = false

    private var isLatest: Bool { message.id == conversation.latest?.id }

    var body: some View {
        if message.isDraft, conversation.messages.count > 1 {
            draft
        } else if conversation.isUnfolded(message) {
            unfolded.transition(.opacity)
        } else {
            folded.transition(.opacity)
        }
    }

    // MARK: A line

    private var folded: some View {
        line(name: Text(verbatim: app.sender(of: message)), hint: "展开这封邮件") { conversation.toggle(message) }
            .contextMenu { MessageMenu(message: message, mail: conversation.body(of: message), actions: actions) }
            .tint(.ink)
    }

    /// An answer that was begun: it goes on where it was left.
    private var draft: some View {
        line(name: Text("草稿").foregroundStyle(.danger), hint: "继续写") { app.router.compose(.draft(messageId: message.id)) }
    }

    private func line(name: Text, hint: LocalizedStringKey, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 11) {
                Avatar(name: message.from.displayName, email: message.from.email, size: 32)
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 8) {
                        name.font(15, .semibold).lineLimit(1)
                        Spacer(minLength: 0)
                        if !message.attachments.isEmpty { Image(systemName: "paperclip").font(.system(size: 12)).foregroundStyle(.ink3) }
                        Text(verbatim: DateText.short(Date(ms: message.date))).font(13.5).foregroundStyle(.ink3)
                    }
                    Text(verbatim: message.snippet.split(whereSeparator: \.isWhitespace).joined(separator: " "))
                        .font(14)
                        .foregroundStyle(.ink3)
                        .lineLimit(1)
                }
            }
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(.rect)
        }
        .buttonStyle(.pressable(0.985))
        .foregroundStyle(.ink)
        .accessibilityElement(children: .combine)
        .accessibilityHint(hint)
    }

    // MARK: All of it

    private var unfolded: some View {
        let mail = conversation.body(of: message), translation = conversation.translation(of: message)
        return VStack(alignment: .leading, spacing: 0) {
            MessageHeader(
                message: message, thread: conversation.summary, verdict: conversation.verdict(on: message), isLatest: isLatest, showsDetails: $showsDetails,
                fold: conversation.messages.count > 1 ? { conversation.toggle(message) } : nil
            )
            .contextMenu { MessageMenu(message: message, mail: mail, actions: actions) }
            .tint(.ink)
            if showsDetails { MessageDetails(message: message).padding(.top, 12).transition(.opacity) }
            if let state = message.localState { DeliveryNote(message: message, state: state).padding(.top, 13) }
            if let code = message.otpCode { CodeChip(code: code) {}.padding(.top, 13) }
            MessageStrip(mail: mail, verdict: conversation.verdict(on: message), unsubscribe: unsubscribe)
            TranslationBar(translation: translation)
            MailBodyView(message: message, content: mail, bleed: 10).padding(.top, 15)
            // Below the body, so they wait for it instead of being pushed down by it.
            if mail.isDrawn || mail.hasFailed { AttachmentList(message: message, mail: mail).transition(.opacity) }
        }
        .padding(.top, 16)
        .padding(.bottom, 18)
        .animation(.easeOut(duration: 0.2), value: mail.isDrawn)
        .task(id: mail.phase) { await translation.look(app) }
        .task { await conversation.judge(message, in: app) }
        .onChange(of: mail.pages) { Task { await translation.putBack() } }
    }

    private var unsubscribe: (() -> Void)? {
        guard let list, let thread = conversation.summary else { return nil }
        return { list.leave(thread: thread, in: app, actions: actions) }
    }
}

/// A message of the user's own that has not reached its people yet.
private struct DeliveryNote: View {
    @Environment(AppModel.self) private var app
    let message: MessageDetail
    let state: String

    var body: some View {
        // The note keeps its own distance from the edge of a page.
        note.padding(.horizontal, -16)
    }

    @ViewBuilder private var note: some View {
        let edit = (title: LocalizedStringKey("再次编辑"), run: { app.editAgain(message) })
        switch state {
        case "queued": Notice(icon: "paperplane", text: Text("等待投递"))
        case "failed": Notice(icon: "exclamationmark.circle", text: Text("投递失败，草稿已保留"), isWarning: true, action: edit)
        case "uncertain": Notice(icon: "questionmark.circle", text: Text("投递结果待确认"), isWarning: true, action: edit)
        default: EmptyView()
        }
    }
}

extension AppModel {
    /// Whether an address is one of the user's own.
    func isMine(_ email: String) -> Bool {
        accounts.contains { $0.email.caseInsensitiveCompare(email) == .orderedSame }
    }

    func sender(of message: MessageDetail) -> String {
        message.isSent || isMine(message.from.email) ? String(localized: "我") : message.from.displayName
    }
}
