import SwiftUI

/// The right page: what comes after the card on top. A tap takes one out of the pile and puts it
/// there. At the end it says what became of them all.
struct FlowNext: View {
    @Environment(AppModel.self) private var app
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let pile: FlowPile

    var body: some View {
        ScrollView {
            LazyVStack(spacing: 0) {
                if pile.isFinished {
                    ForEach(pile.done.reversed()) { card in FlowRow(card: card, isFirst: card.id == pile.done.last?.id) }
                } else {
                    let following = pile.queue.dropFirst()
                    ForEach(following) { card in
                        Button { pile.bring(card, flies: !reduceMotion, in: app) } label: { FlowRow(card: card, isFirst: card.id == following.first?.id) }
                            .buttonStyle(.pressable(0.985))
                            .accessibilityHint("放到最上面")
                            .transition(.opacity)
                    }
                    note(following)
                }
            }
            .padding(.bottom, 24)
        }
        .scrollIndicators(.hidden)
        .scrollBounceBehavior(.basedOnSize)
        .mask {
            VStack(spacing: 0) {
                Color.black
                LinearGradient(colors: [.black, .clear], startPoint: .top, endPoint: .bottom).frame(height: 28)
            }
        }
    }

    /// Below the rows: those that are not read in yet, or that there are none.
    @ViewBuilder private func note(_ following: ArraySlice<FlowCard>) -> some View {
        let more = pile.remaining - pile.queue.count
        Group {
            if more > 0 {
                Text("还有 \(more) 封").task(id: pile.queue.count) { await pile.readOn(in: app) }
            } else if following.isEmpty, pile.top != nil {
                Text("这是最后一封")
            }
        }
        .font(14)
        .foregroundStyle(.ink3)
        .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)
        .padding(.leading, 6)
    }
}

/// A conversation in one line and a half. One that was dealt with says how.
private struct FlowRow: View {
    var card: FlowCard
    var isFirst: Bool

    var body: some View {
        let sender = card.sender
        HStack(spacing: 12) {
            Avatar(name: sender.name, email: sender.email, size: 38)
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 7) {
                    if card.outcome == nil, card.thread.isUnread { Circle().fill(.brand).frame(width: 8, height: 8).accessibilityLabel("未读") }
                    Text(verbatim: sender.displayName).font(15.5, .semibold)
                    Spacer(minLength: 0)
                    Text(verbatim: DateText.short(card.thread.date)).font(13).foregroundStyle(.ink3)
                }
                Text(verbatim: card.thread.title).font(14.5).foregroundStyle(.ink2)
            }
            .lineLimit(1)
            if let outcome = card.outcome {
                Image(systemName: outcome.icon)
                    .font(.system(size: 17, weight: .medium))
                    .foregroundStyle(outcome.tint)
                    .frame(width: 28)
                    .accessibilityLabel(outcome.name)
            }
        }
        .padding(.vertical, 10)
        .padding(.horizontal, 6)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(alignment: .top) { if !isFirst { Color.hairline.frame(height: 0.5).padding(.leading, 56) } }
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }
}

private extension FlowOutcome {
    var icon: String {
        switch self {
        case .archive: "checkmark"
        case .snooze: "clock"
        case .trash: "trash"
        }
    }

    var tint: Color {
        switch self {
        case .archive: SwipeAction.archive.tint
        case .snooze: SwipeAction.snooze.tint
        case .trash: SwipeAction.trash.tint
        }
    }

    var name: Text {
        switch self {
        case .archive: Text("完成")
        case .snooze: Text("稍后")
        case .trash: Text("删除")
        }
    }
}

/// The half that lies on the table: a finger that moves here moves the card above, so that no hand
/// covers the letter.
struct FlowPad: View {
    var actions: FlowActions

    var body: some View {
        // How far the card has gone.
        let way = actions.card.offset.width
        HStack(spacing: 0) {
            sign("稍后", icon: "arrow.left", tint: SwipeAction.snooze.tint, pull: -way)
            Spacer(minLength: 0)
            Text("在这里左右划，不会挡住信").font(14).foregroundStyle(.ink3).balanced().opacity(way == 0 ? 1 : 0.35)
            Spacer(minLength: 0)
            sign("完成", icon: "arrow.right", tint: SwipeAction.archive.tint, pull: way)
        }
        .padding(.horizontal, 26)
        // The card itself can be reached, and has the same actions.
        .accessibilityHidden(true)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .overlay(alignment: .top) { actions.padding(16) }
        .background(.card.opacity(0.5), in: .rect(cornerRadius: 34, style: .continuous))
        .overlay { RoundedRectangle(cornerRadius: 34, style: .continuous).strokeBorder(Color.hairline, lineWidth: 0.5) }
        .contentShape(.rect)
        .animation(.easeOut(duration: 0.2), value: way == 0)
    }

    /// What lies in a direction; it lights up while a card is on its way there.
    private func sign(_ title: LocalizedStringKey, icon: String, tint: Color, pull: CGFloat) -> some View {
        let light = min(1, max(0, (pull - 24) / 80))
        return VStack(spacing: 6) {
            Image(systemName: icon).font(.system(size: 21, weight: .medium))
            Text(title).font(13, .medium)
        }
        .foregroundStyle(Color.ink3.mix(with: tint, by: light))
        .scaleEffect(1 + 0.12 * light)
    }
}
