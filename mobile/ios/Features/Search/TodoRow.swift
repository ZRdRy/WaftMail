import SwiftUI

/// One to-do: a circle to tick, its words (edited where they stand), the mail it came from and
/// the day it is due.
struct TodoRow: View {
    @Environment(AppModel.self) private var app
    var item: MailTodo
    var isTicked: Bool
    var sender: Participant?
    var isEditing: Bool
    var focus: FocusState<TodosPage.Focus?>.Binding
    var onToggle: () -> Void
    var onEdit: () -> Void
    var onRename: (String) -> Void

    @State private var draft = ""

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            circle
            VStack(alignment: .leading, spacing: 5) {
                title
                source
            }
            Spacer(minLength: 0)
            due
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 13)
        .contentShape(.rect)
    }

    private var circle: some View {
        Button(action: onToggle) {
            ZStack {
                Circle().strokeBorder(.ink4, lineWidth: 1.6).opacity(isTicked ? 0 : 1)
                Circle().fill(.positive).scaleEffect(isTicked ? 1 : 0.4).opacity(isTicked ? 1 : 0)
                Image(systemName: "checkmark")
                    .font(.system(size: 13, weight: .bold))
                    .foregroundStyle(.white)
                    .scaleEffect(isTicked ? 1 : 0.4)
                    .opacity(isTicked ? 1 : 0)
                    .accessibilityHidden(true)
            }
            .frame(width: 25, height: 25)
            .contentShape(.rect.inset(by: -12))
        }
        .buttonStyle(.plain)
        .animation(.spring(response: 0.3, dampingFraction: 0.62), value: isTicked)
        .accessibilityLabel("完成")
        .accessibilityAddTraits(isTicked ? .isSelected : [])
    }

    @ViewBuilder private var title: some View {
        if isEditing {
            // Grows with its words; the return key keeps them.
            TextField("待办", text: Binding { draft } set: { text in
                if text.contains(where: \.isNewline) { focus.wrappedValue = nil } else { draft = String(text.prefix(160)) }
            }, axis: .vertical)
                .submitLabel(.done)
                .focused(focus, equals: .item(item.id))
                .font(16.5)
                .lineSpacing(4)
                .padding(.vertical, 2)
                .onAppear {
                    draft = item.title
                    focus.wrappedValue = .item(item.id)
                }
                .onDisappear { onRename(draft) }
        } else {
            Button(action: onEdit) {
                Text(verbatim: item.title)
                    .font(16.5)
                    .lineSpacing(4)
                    .strikethrough(isTicked)
                    .foregroundStyle(isTicked ? .ink3 : .ink)
                    .multilineTextAlignment(.leading)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.vertical, 2)
                    .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityHint("编辑")
        }
    }

    @ViewBuilder private var source: some View {
        if let threadId = item.threadId {
            Button {
                UIApplication.shared.endEditing()
                app.router.push(.thread(ThreadRef(id: threadId, messageId: item.messageId, order: [threadId])), from: .todos)
            } label: {
                HStack(spacing: 6) {
                    if let sender { Avatar(name: sender.name, email: sender.email, size: 18) }
                    Text(verbatim: line).font(13.5).foregroundStyle(.ink3).lineLimit(1)
                }
                .frame(minHeight: 20)
                .contentShape(.rect.inset(by: -8))
            }
            .buttonStyle(.pressable(0.98))
            .accessibilityLabel(Text(plain: "打开原邮件：\(line)"))
        }
    }

    /// Whom it is from and what about.
    private var line: String {
        let subject = item.sourceSubject.orNoSubject
        guard let sender else { return subject }
        return "\(sender.displayName) · \(subject)"
    }

    @ViewBuilder private var due: some View {
        if !item.completed, let date = item.dueDate {
            let days = DateText.days(from: .now, to: date)
            Text(verbatim: dueText(date, days: days))
                .font(13.5, days <= 0 ? .semibold : .regular)
                .foregroundStyle(days <= 0 ? .amber : .ink3)
                .lineLimit(1)
                .fixedSize()
                .padding(.top, 4)
        }
    }

    private func dueText(_ date: Date, days: Int) -> String {
        switch days {
        case -1: String(localized: "昨天")
        case 0: String(localized: "今天")
        case 1: String(localized: "明天")
        case 2..<7: date.formatted(.dateTime.weekday(.abbreviated))
        default: DateText.day(date)
        }
    }
}

private extension MailTodo {
    /// The day it is due, in this phone's calendar.
    var dueDate: Date? {
        guard let parts = dueOn?.split(separator: "-").compactMap({ Int($0) }), parts.count == 3 else { return nil }
        return Calendar(identifier: .gregorian).date(from: DateComponents(year: parts[0], month: parts[1], day: parts[2]))
    }
}
