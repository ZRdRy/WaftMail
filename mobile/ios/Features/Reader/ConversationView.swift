import SwiftUI

/// The subject with what Waft knows about the mail under it, what is wrong with it if anything is,
/// and the messages.
struct ConversationView: View {
    @Environment(AppModel.self) private var app
    let conversation: Conversation
    let list: MailingList?
    let search: MailSearch
    var actions: ReaderActions
    /// The page is not yet where the reader was before the display was folded or unfolded.
    @State private var isOnItsWay: Bool

    init(conversation: Conversation, list: MailingList?, search: MailSearch, actions: ReaderActions) {
        self.conversation = conversation
        self.list = list
        self.search = search
        self.actions = actions
        _isOnItsWay = State(initialValue: conversation.isHalfRead)
    }

    var body: some View {
        switch conversation.phase {
        case .loading:
            Color.clear.frame(height: 1)
        case .ready:
            if let thread = conversation.summary { page(thread) }
        case .gone:
            BlankState(Text("这封邮件已经不在了"), detail: Text("它可能在别的设备上被删除了")).padding(.top, 120)
        case .failed(let reason):
            VStack(spacing: 14) {
                BlankState(Text("打不开这封邮件"), detail: Text(verbatim: reason))
                Button("重试") { Task { await conversation.load(app) } }.buttonStyle(.wide(.soft)).frame(width: 160)
            }
            .padding(.top, 120)
        }
    }

    private func page(_ thread: ThreadSummary) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(search.marked(conversation.title))
                .font(25, .bold)
                .lineSpacing(3)
                .textSelection(.enabled)
                .contentTransition(.opacity)
                .accessibilityAddTraits(.isHeader)
            tags(thread)
            if let message = conversation.risky, let verdict = conversation.verdict(on: message) {
                RiskCard(message: message, report: SecurityReport(analysis: verdict)) { actions.perform { app.mail.spam(message) } }.transition(.opacity)
            }
            messages
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .opacity(isOnItsWay ? 0 : 1)
        .onChange(of: conversation.returns) { withAnimation(.easeOut(duration: 0.16)) { isOnItsWay = false } }
        .task {
            // Should it not find the place, it is shown all the same.
            guard isOnItsWay, (try? await Task.sleep(for: .seconds(1.2))) != nil else { return }
            isOnItsWay = false
        }
        .onChange(of: app.todosRevision) { Task { await conversation.loadTodos(app) } }
    }

    private func tags(_ thread: ThreadSummary) -> some View {
        Flow(spacing: 7) {
            ForEach(app.labels(of: thread.accountId).filter { !$0.isSystem && thread.labels.contains($0.remoteName) }) { label in
                Chip(Text(verbatim: label.name), .tinted(Color(css: label.color) ?? .ink3))
            }
            if let account = app.account(thread.accountId) {
                let count = conversation.messages.count
                Text(plain: count > 1 ? "\(app.name(of: account)) · \(count) 封" : "\(app.name(of: account))")
                    .font(13.5)
                    .foregroundStyle(.ink3)
                    .lineLimit(1)
                    .frame(minHeight: 22)
            }
            if let until = thread.snoozeUntil {
                Chip(Text(verbatim: DateText.future(Date(ms: until))), icon: "clock", .tinted(Color(hex: 0xd97706)))
            }
            TodoChip(conversation: conversation)
        }
        .animation(Motion.standard, value: conversation.todos.isEmpty)
        .padding(.top, 8)
        .padding(.bottom, 4)
    }

    @ViewBuilder private var messages: some View {
        let hidden = Set(conversation.hiddenMessages.map(\.id))
        let shown = conversation.messages.filter { !hidden.contains($0.id) }
        ForEach(shown) { message in
            if message.id != shown.first?.id { Color.hairline.frame(height: 0.5) }
            MessageView(
                conversation: conversation, message: message, list: message.id == conversation.latest?.id ? list : nil, actions: actions
            )
            if !hidden.isEmpty, message.id == shown.first?.id {
                Color.hairline.frame(height: 0.5)
                Button { conversation.showAll() } label: {
                    Text("显示全部 \(conversation.messages.count) 封")
                        .font(15, .medium)
                        .foregroundStyle(.brandText)
                        .frame(maxWidth: .infinity, minHeight: 48)
                }
                .buttonStyle(.pressable)
            }
        }
    }
}
