import SwiftUI

/// A conversation on a card: who, when, what about, and its latest message to read right there.
struct FlowCardView: View {
    @Environment(AppModel.self) private var app
    var card: FlowCard
    /// Only the top card shows what it says; those below are paper.
    var isTop: Bool
    var onStar: () -> Void
    /// `nil` where they stand elsewhere, and the letter has the room.
    var actions: FlowActions?

    /// Setting a letter up takes a moment, which would show while the pile moves: below the top
    /// card it waits until that is over.
    @State private var isAtRest = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
            Text(verbatim: card.translation?.subject ?? card.thread.title)
                .font(22, .bold)
                .lineSpacing(2)
                .lineLimit(4)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
                .padding(.top, 14)
            if card.thread.securityRisk == "danger" { warning.padding(.top, 12) }
            letter.padding(.top, 10)
            actions?.padding(.top, 12)
        }
        .padding(EdgeInsets(top: 20, leading: 20, bottom: 16, trailing: 20))
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .opacity(isTop ? 1 : 0)
        .animation(.easeOut(duration: 0.25), value: isTop)
        .background {
            RoundedRectangle(cornerRadius: 34, style: .continuous)
                .fill(.card)
                .stroke(Color.hairline, lineWidth: 0.5)
                .shadow(color: Color(hex: 0x142c62, opacity: 0.16), radius: 17, y: 14)
        }
        .contentShape(.rect(cornerRadius: 34, style: .continuous))
        .task {
            try? await Task.sleep(for: .milliseconds(500))
            isAtRest = true
        }
    }

    private var header: some View {
        let sender = card.sender
        return HStack(spacing: 12) {
            Avatar(name: sender.name, email: sender.email)
            VStack(alignment: .leading, spacing: 1) {
                Text(verbatim: sender.displayName).font(16.5, .bold)
                Text(verbatim: when).font(13).foregroundStyle(.ink3)
            }
            .lineLimit(1)
            .accessibilityElement(children: .combine)
            Spacer(minLength: 0)
            Button(action: onStar) {
                Image(systemName: card.thread.isStarred ? "star.fill" : "star")
                    .font(.system(size: 21, weight: .medium))
                    .foregroundStyle(card.thread.isStarred ? .amber : .ink3)
                    .contentTransition(.symbolEffect(.replace))
                    .frame(width: 44, height: 44)
            }
            .buttonStyle(.pressable(0.85))
            .shortcut(.star)
            .padding(.trailing, -10)
            .accessibilityLabel("星标")
            .accessibilityAddTraits(card.thread.isStarred ? .isSelected : [])
        }
    }

    /// The time, and the mailbox when there are several.
    private var when: String {
        let date = DateText.full(card.message.map { Date(ms: $0.date) } ?? card.thread.date)
        guard app.accounts.count > 1, let account = app.account(card.thread.accountId) else { return date }
        return "\(date) · \(app.name(of: account))"
    }

    private var warning: some View {
        HStack(alignment: .top, spacing: 11) {
            Image(systemName: "exclamationmark.shield").font(.system(size: 20, weight: .medium)).foregroundStyle(.danger)
            VStack(alignment: .leading, spacing: 2) {
                Text("高危钓鱼风险").font(15.5, .semibold).foregroundStyle(.danger)
                Text("不要点链接，也不要填密码。").font(14).foregroundStyle(.ink2)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 11)
        .background(.dangerSoft, in: .rect(cornerRadius: 18, style: .continuous))
        .accessibilityElement(children: .combine)
    }

    private var letter: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                if let message = card.message, isTop || isAtRest {
                    MailBodyView(message: message, content: card.translation?.mail)
                    let files = message.attachments.filter { !$0.isInline }
                    if !files.isEmpty {
                        Flow(spacing: 8) { ForEach(files) { Chip(Text(verbatim: $0.filename), icon: "paperclip") } }
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.bottom, 30)
        }
        .scrollIndicators(.hidden)
        .scrollBounceBehavior(.basedOnSize)
        .mask {
            VStack(spacing: 0) {
                Color.black
                LinearGradient(colors: [.black, .clear], startPoint: .top, endPoint: .bottom).frame(height: 34)
            }
        }
        .task(id: card.translation?.mail.phase) { await card.translation?.look(app) }
        .onChange(of: card.translation?.mail.pages) { Task { await card.translation?.putBack() } }
    }
}

/// What else can be done with a letter.
struct FlowActions: View {
    @Environment(AppModel.self) private var app
    let pile: FlowPile
    var card: FlowCard
    var onOpen: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            if let translation = card.translation, translation.language != nil { translate(translation) }
            if card.canBeAnswered(in: app) { small("AI 回复", icon: "sparkles") { pile.answer(in: app) }.shortcut(.aiReply) }
            Spacer(minLength: 0)
            small("打开", icon: "arrow.up.left.and.arrow.down.right", action: onOpen)
        }
    }

    private func translate(_ translation: MailTranslation) -> some View {
        let title: LocalizedStringKey
        switch translation.state {
        case .original: title = "翻译"
        case .working: title = "停止"
        case .translated: title = "原文"
        }
        return small(title, icon: "translate") { pile.toggleTranslation(in: app) }.shortcut(.translate)
    }

    private func small(_ title: LocalizedStringKey, icon: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Image(systemName: icon).font(.system(size: 15, weight: .medium)).foregroundStyle(.brand)
                Text(title).font(14.5, .medium).lineLimit(1).minimumScaleFactor(0.7)
            }
            .padding(.horizontal, 14)
            .frame(minHeight: 38)
            .background(.wash, in: .capsule)
            .contentShape(.rect.inset(by: -4))
        }
        .buttonStyle(.pressable)
    }
}

/// Puts a card where the finger has it: moved, a little tilted, with a stamp that says what
/// letting go will do.
struct FlowThrow: ViewModifier, Animatable {
    var card: FlowCard
    var offset: CGSize
    var tilts: Bool

    nonisolated var animatableData: CGSize.AnimatableData {
        get { offset.animatableData }
        set { offset.animatableData = newValue }
    }

    func body(content: Content) -> some View {
        // Read by a finger that catches the card on its way.
        let _ = card.shown = offset
        content
            .overlay(alignment: .top) {
                HStack {
                    stamp("完成", SwipeAction.archive.tint, pull: offset.width).rotationEffect(.degrees(-8))
                    Spacer()
                    stamp("稍后", SwipeAction.snooze.tint, pull: -offset.width).rotationEffect(.degrees(8))
                }
                .padding(.horizontal, 22)
                .padding(.top, 24)
                .accessibilityHidden(true)
            }
            .rotationEffect(.degrees(tilts ? min(14, max(-14, offset.width / 26)) : 0), anchor: .bottom)
            .offset(offset)
    }

    private func stamp(_ title: LocalizedStringKey, _ color: Color, pull: CGFloat) -> some View {
        Text(title)
            .font(.system(size: 19, weight: .bold))
            .foregroundStyle(.white)
            .padding(.horizontal, 18)
            .padding(.vertical, 7)
            .background(color, in: .capsule)
            .opacity(min(1, max(0, (pull - 24) / 80)))
    }
}

/// Puts a card under those above it: a little lower and smaller with each.
struct FlowDepth: ViewModifier, Animatable {
    var depth: CGFloat

    nonisolated var animatableData: CGFloat {
        get { depth }
        set { depth = newValue }
    }

    func body(content: Content) -> some View {
        content.scaleEffect(1 - depth * 0.05, anchor: .bottom).offset(y: depth * 13)
    }
}
