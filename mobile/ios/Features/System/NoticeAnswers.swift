import UIKit
import UserNotifications

/// Does what the user chooses in a notification, also when the app was started in the
/// background only for that.
final class NoticeAnswers: NSObject, UNUserNotificationCenterDelegate {
    private var app: AppModel { .shared }

    /// While the app is on the screen, its own pages show new mail.
    func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
        withCompletionHandler done: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        done(notification.request.content.categoryIdentifier.isEmpty && notification.request.identifier != MailNotices.plain ? [.banner, .sound] : [])
    }

    func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
        withCompletionHandler done: @escaping () -> Void
    ) {
        let info = NoticeInfo(response.notification.request.content.userInfo)
        let text = (response as? UNTextInputNotificationResponse)?.userText
        var work: Task<Void, Never>?
        let time = BackgroundTime("Notification") { work?.cancel() }
        work = Task {
            if response.actionIdentifier == UNNotificationDefaultActionIdentifier {
                open(info, isUnsent: response.notification.request.identifier.hasPrefix(MailNotices.unsent))
            } else if let action = NoticeAction(rawValue: response.actionIdentifier) {
                await perform(action, info, text)
            }
            done()
            time.end()
        }
    }

    /// The button "通知设置" of the system's own page.
    func userNotificationCenter(_ center: UNUserNotificationCenter, openSettingsFor notification: UNNotification?) {
        app.router.show([.settings(.root), .settings(.notifications)])
    }

    private func open(_ info: NoticeInfo, isUnsent: Bool) {
        AppLock.shared.whenUnlocked { [app] in
            if isUnsent { return app.router.show([.list(MailList(role: .drafts))]) }
            app.open(thread: info.thread, message: info.message, of: info.account)
            if let reply = info.reply, let thread = info.thread { app.router.compose(.reply(threadId: thread, messageId: info.message, text: reply)) }
        }
    }

    func perform(_ action: NoticeAction, _ info: NoticeInfo, _ text: String?) async {
        if action == .copy, let code = info.code {
            AppLock.shared.waitForButton()
            SignInCodes.shared.forget(info.thread)
            await UIApplication.shared.becomesActive()
            Clipboard.put(code)
            Haptic.success()
            if AppLock.shared.isCovered { AppLock.shared.say("验证码已复制") } else { app.toasts.show("验证码已复制") }
        }
        guard let thread = info.thread else { return }
        guard await app.isOpened() else {
            if action == .reply, let text { await MailNotices.shared.postLost(text, to: info) }
            return
        }
        switch action {
        case .copy, .copied:
            await SignInCodes.shared.settle(thread)
            CodeActivity.end(thread: thread)
        case .archive:
            await change(thread, .archive)
        case .read:
            await change(thread, .read)
        case .reply:
            await reply(text ?? "", info)
        }
        await app.sendsOut()
        await MailNotices.shared.tidy()
    }

    private func change(_ thread: String, _ change: ThreadChange) async {
        try? await app.core.change([thread], change)
        app.mailChanged([thread])
    }

    private func reply(_ text: String, _ info: NoticeInfo) async {
        guard let thread = info.thread, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        do {
            guard let detail = try await app.core.thread(thread), let account = app.account(detail.summary.accountId),
                  let message = detail.messages.first(where: { $0.id == info.message }) ?? detail.messages.last(where: { !$0.isSent && !$0.isDraft })
            else { return await MailNotices.shared.postLost(text, to: info) }
            let request = ComposeRequest(answering: message, text: text, from: account, isSigned: app.prefs.addsSignature)
            _ = try await app.core.queueSend(request, delay: 0)
        } catch {
            return await MailNotices.shared.postLost(text, to: info)
        }
        await change(thread, .read)
        if app.settings.archiveAfterReply { await change(thread, .archive) }
    }
}

private extension ComposeRequest {
    /// A short answer to the sender alone, without a quote.
    init(answering message: MessageDetail, text: String, from account: Account, isSigned: Bool) {
        let signature = isSigned ? account.signature : ""
        var html = text.components(separatedBy: "\n").map { "<p>\($0.isEmpty ? "<br>" : Self.escaped($0))</p>" }.joined()
        if !signature.isEmpty {
            html += "<br/><br/><div style=\"color:#6e6e73;font-size:13px;\">\(Self.escaped(signature).replacing("\n", with: "<br/>"))</div>"
        }
        self.init(
            accountId: account.id, to: [message.from.email], cc: [], bcc: [],
            subject: message.subject.lowercased().hasPrefix("re:") ? message.subject : "Re: \(message.subject)",
            htmlBody: html, textBody: signature.isEmpty ? text : "\(text)\n\n\(signature)",
            inReplyTo: message.rfcMessageId, references: message.rfcMessageId, threadId: message.threadId, attachments: []
        )
    }

    private static func escaped(_ text: String) -> String {
        text.replacing("&", with: "&amp;").replacing("<", with: "&lt;").replacing(">", with: "&gt;")
    }
}
