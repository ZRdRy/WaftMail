import SwiftUI

/// The mailing list a conversation came from, and how it lets the reader go: with one request,
/// on a page of its own, or by a message to it.
struct MailingList {
    var message: MessageDetail
    var way: UnsubscribeWay

    /// From the latest message that says how to leave its list. Answers of the user's own that
    /// came after it do not hide it.
    static func of(_ conversation: Conversation, in app: AppModel) async -> MailingList? {
        for message in conversation.messages.reversed() where !message.isSent && !message.isDraft && message.listUnsubscribe != nil {
            guard let way = try? await app.core.unsubscribeWay(message) else { continue }
            // Junk must not learn that someone reads it.
            return message.isSpam && way != .page ? nil : MailingList(message: message, way: way)
        }
        return nil
    }

    /// Mail in the inbox is archived once its list was asked.
    func leave(thread: ThreadSummary, in app: AppModel, actions: ReaderActions) {
        let sender = message.from.displayName
        let go = { ask(thread: thread, in: app, actions: actions) }
        switch way {
        case .oneClick:
            app.toasts.ask(Question(
                title: "退订 \(sender)？", text: "Waft 会替你发送退订请求，并把这封归档。归档可以撤销，退订请求发出后不能收回。", confirm: "退订并归档", run: go
            ))
        case .page:
            app.toasts.ask(Question(title: "退订 \(sender)？", text: "这份邮件要在对方的网页上退订。", confirm: "打开退订页面", run: go))
        case .mail:
            // Nothing leaves before the user sends it.
            go()
        }
    }

    private func ask(thread: ThreadSummary, in app: AppModel, actions: ReaderActions) {
        app.attempt {
            app.toasts.show("正在退订…", icon: "bell.slash", seconds: 30)
            let outcome: UnsubscribeOutcome
            do { outcome = try await app.core.unsubscribe(message.id) } catch {
                app.toasts.finish()
                throw error
            }
            app.toasts.finish()
            switch outcome {
            case .unsubscribed:
                Haptic.success()
                guard thread.inInbox, !thread.isTrash else { return app.toasts.show("已退订 \(message.from.displayName)", icon: "bell.slash") }
                actions.leave { app.mail.archive([thread], quiet: true) }
                app.toasts.show("已退订 \(message.from.displayName)，邮件已归档", icon: "bell.slash", seconds: 6) {
                    app.mail.moveToInbox([thread], quiet: true)
                }
            case .openPage(let url, let oneClickFailed):
                if oneClickFailed { app.toasts.show("未能直接退订，请在网页上完成", icon: "exclamationmark.circle", seconds: 6) }
                MailLinks.open(url, words: "", in: message, app: app)
            case .composeMail(let to, let subject, let body):
                app.router.compose(.new(to: to, subject: subject, text: body, from: message.accountId))
            }
        }
    }
}
