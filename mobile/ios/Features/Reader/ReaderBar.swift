import SwiftUI

/// What can be done with the conversation on show, wherever its buttons are.
struct ReaderDeeds {
    let app: AppModel
    let conversation: Conversation
    let thread: ThreadSummary
    let actions: ReaderActions

    /// `nil` while there is no conversation to do anything with.
    init?(_ conversation: Conversation, app: AppModel, actions: ReaderActions) {
        guard conversation.phase == .ready, let thread = conversation.summary else { return nil }
        (self.app, self.conversation, self.thread, self.actions) = (app, conversation, thread, actions)
    }

    struct Deed: Identifiable {
        var name: LocalizedStringKey
        var icon: String
        var shortcut: Shortcut
        var run: () -> Void
        var id: String { icon }
    }

    /// Putting it away.
    var filing: [Deed] {
        let isAway = thread.isArchived || thread.isTrash || thread.isSpam
        var deeds = [Deed(name: isAway ? "移回收件箱" : "归档", icon: isAway ? "tray" : "archivebox", shortcut: .archive) {
            actions.leave { isAway ? app.mail.moveToInbox([thread]) : app.mail.archive([thread]) }
        }]
        if !thread.isTrash, !thread.isSpam {
            deeds.append(Deed(name: "稍后处理", icon: "clock", shortcut: .snooze) { app.router.present(.snooze([thread])) })
        }
        if !thread.isTrash { deeds.append(Deed(name: "删除", icon: "trash", shortcut: .trash, run: trash)) }
        return deeds
    }

    /// Answering it, or going on with what the user wrote. `nil`: there is only the usual answer.
    var ownMail: Deed? {
        guard let latest = conversation.latest else { return nil }
        if latest.isDraft {
            return Deed(name: "继续写", icon: "square.and.pencil", shortcut: .reply) { app.router.compose(.draft(messageId: latest.id)) }
        }
        guard conversation.isOnlySent else { return nil }
        return Deed(name: "再次编辑", icon: "square.and.pencil", shortcut: .reply) { app.editAgain(latest) }
    }

    var aiReply: Deed? {
        guard app.aiEnabled, ownMail == nil, let latest = conversation.latest, !latest.isSent else { return nil }
        return Deed(name: "AI 回复", icon: "sparkles", shortcut: .aiReply) { app.router.present(.aiReply(threadId: thread.id, messageId: latest.id)) }
    }

    func reply(all: Bool = false) { if let latest = conversation.latest { app.reply(to: latest, all: all) } }

    func forward() { if let latest = conversation.latest { app.forward(latest) } }

    private func trash() {
        guard app.settings.confirmBeforeTrash else { return actions.leave { app.mail.trash([thread]) } }
        app.toasts.ask(Question(
            title: "移到废纸篓？", text: "之后还能在废纸篓里找回。", confirm: "移到废纸篓", isDestructive: true
        ) { actions.leave { app.mail.trash([thread], asked: true) } })
    }
}

/// The ways to answer, behind the button that answers.
private struct AnswerChoices: View {
    let deeds: ReaderDeeds

    var body: some View {
        Button("回复", systemImage: "arrowshape.turn.up.left") { deeds.reply() }
        Button("全部回复", systemImage: "arrowshape.turn.up.left.2") { deeds.reply(all: true) }
        Button("转发", systemImage: "arrowshape.turn.up.right") { deeds.forward() }
    }
}

/// The bar at the bottom of the reader, on a page as narrow as a phone: putting the conversation
/// away, and answering it.
struct ReaderBar: View {
    let deeds: ReaderDeeds

    var body: some View {
        GlassEffectContainer(spacing: 0) {
            HStack(spacing: 10) {
                HStack(spacing: 0) { ForEach(deeds.filing) { button($0) } }.glassEffect(.regular.interactive(), in: .capsule)
                Spacer(minLength: 0)
                answer
            }
        }
        .padding(.horizontal, 20)
    }

    private func button(_ deed: ReaderDeeds.Deed) -> some View {
        Button(action: deed.run) {
            Image(systemName: deed.icon).font(.system(size: 20, weight: .medium)).foregroundStyle(.ink).frame(width: 48, height: 48).contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(deed.name)
    }

    @ViewBuilder private var answer: some View {
        if let own = deeds.ownMail {
            Button(action: own.run) { label(own.name, icon: own.icon) }.buttonStyle(.plain)
        } else {
            if let ai = deeds.aiReply { GlassIconButton(ai.name, icon: ai.icon, size: 48, action: ai.run) }
            Menu { AnswerChoices(deeds: deeds) } label: { label("回复", icon: "arrowshape.turn.up.left") } primaryAction: { deeds.reply() }
                .menuOrder(.fixed)
                .buttonStyle(.plain)
                .tint(.ink)
        }
    }

    private func label(_ title: LocalizedStringKey, icon: String) -> some View {
        HStack(spacing: 7) {
            Image(systemName: icon).font(.system(size: 18, weight: .medium))
            Text(title).font(17, .semibold).lineLimit(1).minimumScaleFactor(0.7)
        }
        .foregroundStyle(.white)
        .padding(EdgeInsets(top: 0, leading: 16, bottom: 0, trailing: 20))
        .frame(height: 48)
        .contentShape(.capsule)
        .glassEffect(.regular.tint(.brand).interactive(), in: .capsule)
    }
}

/// The same in the system's own bars: at the side of an iPhone Duo, at the top of a wide page.
struct ReaderTools: ToolbarContent {
    let deeds: ReaderDeeds
    var place: ToolbarItemPlacement

    var body: some ToolbarContent {
        ToolbarItemGroup(placement: place) {
            ForEach(deeds.filing) { deed in button(deed) }
        }
        ToolbarSpacer(.fixed, placement: place)
        if let ai = deeds.aiReply {
            ToolbarItem(placement: place) { button(ai) }
            ToolbarSpacer(.fixed, placement: place)
        }
        ToolbarItem(placement: place) {
            if let own = deeds.ownMail {
                button(own).buttonStyle(.glassProminent).tint(.brand)
            } else {
                // The other ways to answer are in the menu with everything else.
                Button("回复", systemImage: "arrowshape.turn.up.left") { deeds.reply() }
                    .buttonStyle(.glassProminent)
                    .tint(.brand)
            }
        }
        .staysInView()
    }

    private func button(_ deed: ReaderDeeds.Deed) -> some View {
        Button(deed.name, systemImage: deed.icon, action: deed.run).tint(.ink)
    }
}
