import SwiftUI

/// Says under the subject that there is something to do about the mail. A tap lists it, to be
/// ticked off right there. Not among the words of the letter: nobody wrote it to the reader.
struct TodoChip: View {
    let conversation: Conversation
    @State private var isOpen = false

    var body: some View {
        let count = conversation.todos.count { !$0.completed }
        if !conversation.todos.isEmpty {
            Button { isOpen = true } label: {
                Chip(
                    count > 0 ? Text("\(count) 项待办") : Text("待办已完成"), icon: count > 0 ? "checklist" : "checkmark",
                    .tinted(count > 0 ? .positive : .ink3), opens: true
                )
                .contentTransition(.opacity)
                .contentShape(.rect.inset(by: -11))
            }
            .buttonStyle(.pressable)
            .animation(Motion.standard, value: count)
            .popover(isPresented: $isOpen, arrowEdge: .top) {
                TodoList(conversation: conversation, isOpen: $isOpen).presentationCompactAdaptation(.popover)
            }
            .transition(.opacity)
        }
    }
}

/// The to-dos of one conversation.
private struct TodoList: View {
    let conversation: Conversation
    @Binding var isOpen: Bool
    @Environment(AppModel.self) private var app
    @ScaledMetric private var unit: CGFloat = 1

    var body: some View {
        ScrollView {
            VStack(spacing: 0) {
                ForEach(conversation.todos) { todo in row(todo) }
                Color.hairline.frame(height: 0.5).padding(.vertical, 6)
                Button {
                    isOpen = false
                    app.router.visit(.todos)
                } label: {
                    HStack {
                        Text("全部待办").font(16)
                        Spacer(minLength: 0)
                        Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold)).foregroundStyle(.ink3)
                    }
                    .frame(minHeight: 44)
                    .contentShape(.rect)
                }
                .buttonStyle(.pressable)
            }
            .foregroundStyle(.ink)
            .padding(EdgeInsets(top: 10, leading: 18, bottom: 8, trailing: 18))
        }
        .scrollBounceBehavior(.basedOnSize)
        .frame(width: 312)
        .frame(maxHeight: 420)
    }

    private func row(_ todo: MailTodo) -> some View {
        Button { tick(todo) } label: {
            HStack(alignment: .firstTextBaseline, spacing: 11) {
                ZStack {
                    Circle().strokeBorder(.ink4, lineWidth: 1.6).opacity(todo.completed ? 0 : 1)
                    Circle().fill(.positive).scaleEffect(todo.completed ? 1 : 0.4).opacity(todo.completed ? 1 : 0)
                    Image(systemName: "checkmark").font(.system(size: 12, weight: .bold)).foregroundStyle(.white).opacity(todo.completed ? 1 : 0)
                }
                .frame(width: 23, height: 23)
                // Level with the first line, however large that is.
                .alignmentGuide(.firstTextBaseline) { [unit] in $0[VerticalAlignment.center] + 5.7 * unit }
                Text(verbatim: todo.title)
                    .font(16)
                    .strikethrough(todo.completed)
                    .foregroundStyle(todo.completed ? .ink3 : .ink)
                    .lineSpacing(3)
                    .multilineTextAlignment(.leading)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.vertical, 10)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .animation(.spring(response: 0.3, dampingFraction: 0.7), value: todo.completed)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(todo.completed ? .isSelected : [])
        .accessibilityHint(todo.completed ? "放回待处理" : "完成")
    }

    private func tick(_ todo: MailTodo) {
        todo.completed ? Haptic.tap() : Haptic.success()
        conversation.tick(todo, !todo.completed, in: app)
        guard conversation.todos.allSatisfy(\.completed) else { return }
        // Nothing is left to be done here. The tick is seen, then the list goes by itself.
        Task {
            try? await Task.sleep(for: .milliseconds(700))
            if conversation.todos.allSatisfy(\.completed) { isOpen = false }
        }
    }
}

extension AppModel {
    /// Looks for something to do in a message. `known`: something was found in it before.
    func extractTodos(from message: MessageDetail, known: Bool) {
        guard aiEnabled else {
            return toasts.show("先在设置里开启 AI 助手", icon: "sparkles", undoTitle: "去设置") { self.router.visit(.settings(.ai)) }
        }
        attempt {
            self.toasts.show("正在提取待办…", icon: "sparkles", seconds: 60)
            let found: ExtractionSummary
            do { found = try await self.core.extractTodos(accountId: message.accountId, messageId: message.id) } catch {
                self.toasts.finish()
                throw error
            }
            if found.added > 0 {
                Haptic.success()
                self.toasts.show("提取到 \(found.added) 项待办", icon: "checklist", undoTitle: "查看") { self.router.visit(.todos) }
            } else {
                self.toasts.show(known ? "待办都已经在了" : "这封邮件里没有要做的事", icon: "checklist")
            }
        }
    }
}
