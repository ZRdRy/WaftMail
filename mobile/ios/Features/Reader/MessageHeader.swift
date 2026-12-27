import SwiftUI

/// Who wrote a message, to whom and when.
struct MessageHeader: View {
    @Environment(AppModel.self) private var app
    let message: MessageDetail
    let thread: ThreadSummary?
    let verdict: SecurityAnalysis?
    /// The star of the conversation stands on its latest message.
    var isLatest: Bool
    @Binding var showsDetails: Bool
    /// Folds the message: a tap beside the buttons. Not for one that stands alone.
    var fold: (() -> Void)?

    var body: some View {
        HStack(spacing: 11) {
            Avatar(name: message.from.displayName, email: message.from.email)
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 4) {
                    Text(verbatim: app.sender(of: message)).font(16.5, .semibold).lineLimit(1)
                    if !message.isSent, !app.isMine(message.from.email) { SenderBadge(message: message, verdict: verdict) }
                }
                recipients
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            HStack(spacing: 0) {
                Text(verbatim: time).font(13.5).monospacedDigit().foregroundStyle(.ink3).fixedSize()
                if isLatest, let thread { StarButton(thread: thread) }
            }
            .frame(maxHeight: .infinity, alignment: .top)
        }
        .fixedSize(horizontal: false, vertical: true)
        .contentShape(.rect)
        .onTapGesture { fold?() }
        .accessibilityElement(children: .contain)
        .accessibilityActions { if let fold { Button("收起这封邮件", action: fold) } }
    }

    private var recipients: some View {
        Button { withAnimation(Motion.standard) { showsDetails.toggle() } } label: {
            HStack(spacing: 2) {
                line.font(13.5).lineLimit(1)
                Image(systemName: "chevron.down").font(.system(size: 10, weight: .semibold)).rotationEffect(.degrees(showsDetails ? 180 : 0))
            }
            .foregroundStyle(.ink3)
            .contentShape(.rect.inset(by: -10))
        }
        .buttonStyle(.plain)
        .accessibilityLabel("收件人和时间")
        .accessibilityValue(showsDetails ? "已展开" : "已收起")
    }

    private var line: Text {
        let shown = (message.to.isEmpty ? message.cc : message.to).prefix(2).map { app.isMine($0.email) ? String(localized: Words.toMe) : $0.displayName }
        let names = shown.joined(separator: String(localized: "、", comment: "Between names"))
        let count = message.to.count + message.cc.count + message.bcc.count
        // As on many mailing lists.
        if names.isEmpty { return Text("收件人未公开") }
        return count > shown.count ? Text(plain: "发给\(names) 等 \(count) 人") : Text(plain: "发给\(names)")
    }

    private var time: String {
        let date = Date(ms: message.date)
        return switch DateText.days(from: date, to: .now) {
        case 0: DateText.time(date)
        case 1..<7: "\(DateText.short(date)) \(DateText.time(date))"
        default: DateText.short(date)
        }
    }
}

private struct StarButton: View {
    @Environment(AppModel.self) private var app
    let thread: ThreadSummary
    @State private var isOn: Bool?

    var body: some View {
        let isStarred = isOn ?? thread.isStarred
        Button {
            isOn = !isStarred
            app.mail.setStarred([thread], !isStarred)
        } label: {
            Image(systemName: isStarred ? "star.fill" : "star")
                .font(.system(size: 18))
                .foregroundStyle(isStarred ? .amber : .ink3)
                .symbolEffect(.bounce, value: isStarred)
                .frame(width: 34, height: 40)
                .contentShape(.rect.inset(by: -5))
        }
        .buttonStyle(.plain)
        .padding(EdgeInsets(top: -10, leading: 0, bottom: -6, trailing: -10))
        .accessibilityLabel("星标")
        .accessibilityAddTraits(isStarred ? .isSelected : [])
        .onChange(of: thread.isStarred) { isOn = nil }
    }
}

/// Everyone a message went to, and exactly when.
struct MessageDetails: View {
    @Environment(AppModel.self) private var app
    let message: MessageDetail

    var body: some View {
        Grid(alignment: .topLeading, horizontalSpacing: 12, verticalSpacing: 10) {
            people("发件人", [message.from])
            if let answers = message.replyTo, !answers.isEmpty, answers != [message.from] { people("回复到", answers) }
            people("收件人", message.to)
            people("抄送", message.cc)
            people("密送", message.bcc)
            GridRow {
                Text("时间").foregroundStyle(.ink3)
                Text(verbatim: DateText.full(Date(ms: message.date)))
            }
        }
        .font(14)
        .padding(.horizontal, 14)
        .padding(.vertical, 14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.wash, in: .rect(cornerRadius: 18, style: .continuous))
    }

    private func people(_ title: LocalizedStringKey, _ people: [Participant]) -> some View {
        ForEach(Array(people.enumerated()), id: \.offset) { index, person in
            GridRow {
                Text(index == 0 ? title : "").foregroundStyle(.ink3).gridColumnAlignment(.leading)
                Button { copy(person.email) } label: { Self.words(for: person) }
                    .buttonStyle(.plain)
                    .accessibilityHint("拷贝地址")
            }
        }
    }

    private static func words(for person: Participant) -> some View {
        let name = Text(verbatim: person.name).fontWeight(.medium).foregroundStyle(.ink)
        let address = Text(verbatim: person.email).foregroundStyle(.ink2)
        let icon = Text(Image(systemName: "square.on.square")).font(.system(size: 11)).foregroundStyle(.ink3)
        return (person.name.isEmpty ? Text("\(address) \(icon)") : Text("\(name) \(address) \(icon)"))
            .multilineTextAlignment(.leading)
            .contentShape(.rect)
    }

    private func copy(_ address: String) {
        UIPasteboard.general.string = address
        Haptic.tap()
        app.toasts.show("已拷贝 \(address)", icon: "square.on.square")
    }
}
