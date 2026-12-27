import Intents
import SwiftUI
import UserNotifications

/// A letter to tell about: the latest unread message of a conversation, and its notification.
struct Letter {
    var thread: ThreadSummary
    var message: MessageDetail
    var code: String?
    var hasSignInLink = false

    init?(_ detail: ThreadDetail) {
        let incoming = detail.messages.filter { $0.isUnread && !$0.isSent && !$0.isDraft && !$0.isSpam }
        guard let message = incoming.max(by: { $0.date < $1.date }) else { return nil }
        thread = detail.summary
        self.message = message
        code = message.otpCode
    }

    /// Somebody is waiting for it to sign in.
    var isSignIn: Bool { code != nil || hasSignInLink }

    /// From a person rather than a system or a mailing list. The sorting model knows best; without
    /// it, the same signs count that the mail code goes by.
    var isPersonal: Bool {
        if isSignIn { return false }
        if let category = thread.triageCategory { return category == "people" }
        return (message.listUnsubscribe ?? "").isEmpty && !Self.isAutomated(message.from.email)
    }

    /// Whether an answer goes to the sender, who is all that the notification shows.
    private var canAnswer: Bool {
        isPersonal && (message.replyTo ?? []).allSatisfy { $0.email.lowercased() == message.from.email.lowercased() }
    }

    private static func isAutomated(_ address: String) -> Bool {
        let name = address.prefix { $0 != "@" }.lowercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber) }
        let words = [
            "noreply", "donotreply", "notification", "notifications", "notify", "mailerdaemon",
            "postmaster", "bounce", "bounces", "alert", "alerts", "newsletter", "automated",
        ]
        return words.contains { name.hasPrefix($0) || name.hasSuffix($0) }
    }

    // MARK: Its notification

    /// `sounds`: the first of several that came together; the others join it quietly.
    /// `canSend`: the mailbox can answer.
    func notice(sounds: Bool, canSend: Bool) -> UNNotificationContent {
        let content = UNMutableNotificationContent()
        content.title = senderName
        content.subtitle = Self.line(thread.title, 80)
        let snippet = Self.line(message.snippet, 160)
        content.body = snippet
        if let code, !snippet.contains(code) { content.body = String(localized: "验证码 \(CodeChip.grouped(code))") }
        content.threadIdentifier = thread.accountId
        content.categoryIdentifier = (code != nil ? NoticeKind.code : canAnswer && canSend ? .person : .letter).rawValue
        content.userInfo = NoticeInfo(
            thread: thread.id, message: message.id, account: thread.accountId, code: code, readable: code.map { CodeChip.grouped($0) }
        ).userInfo
        content.sound = sounds ? .default : nil
        content.interruptionLevel = isSignIn ? .timeSensitive : sounds ? .active : .passive
        content.relevanceScore = isSignIn ? 1 : isPersonal ? 0.7 : 0.3
        return content
    }

    /// The same with the sender's picture, the way iOS shows messages from people.
    func signed(_ notice: UNNotificationContent, to mailbox: String) async -> UNNotificationContent {
        await Self.signed(notice, address: message.from.email, picture: picture, conversation: thread.id, mailbox: mailbox)
    }

    private var senderName: String {
        let name = Self.line(message.from.displayName, 40)
        return name.isEmpty ? String(localized: "未知发件人") : name
    }

    /// Drawn without the graphics processor, which iOS keeps for the app in front.
    private var picture: Data {
        let size = CGSize(width: 180, height: 180)
        let avatar = ImageRenderer(content: Avatar(name: message.from.displayName, email: message.from.email, size: size.width))
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        return UIGraphicsImageRenderer(size: size, format: format).pngData { context in
            context.cgContext.concatenate(CGAffineTransform(a: 1, b: 0, c: 0, d: -1, tx: 0, ty: size.height))
            avatar.render { _, draw in draw(context.cgContext) }
        }
    }

    /// Away from the main thread: iOS stores the picture in another process before it answers.
    @concurrent private static func signed(
        _ notice: UNNotificationContent, address: String, picture: Data, conversation: String, mailbox: String
    ) async -> UNNotificationContent {
        let sender = INPerson(
            personHandle: INPersonHandle(value: address, type: .emailAddress), nameComponents: nil, displayName: notice.title,
            image: INImage(imageData: picture), contactIdentifier: nil, customIdentifier: nil
        )
        let owner = INPerson(
            personHandle: INPersonHandle(value: mailbox, type: .emailAddress), nameComponents: nil, displayName: mailbox,
            image: nil, contactIdentifier: nil, customIdentifier: nil
        )
        // iOS leaves out the subject of a message from a person. The name of a group it shows, in the same place.
        let intent = INSendMessageIntent(
            recipients: [owner], outgoingMessageType: .outgoingMessageText, content: notice.body,
            speakableGroupName: INSpeakableString(spokenPhrase: notice.subtitle),
            conversationIdentifier: conversation, serviceName: nil, sender: sender, attachments: nil
        )
        return (try? notice.updating(from: intent)) ?? notice
    }

    /// On one line and not too long, without the invisible characters that can turn text around.
    private static func line(_ text: String, _ limit: Int) -> String {
        let visible = String(String.UnicodeScalarView(text.unicodeScalars.map { $0.properties.isWhitespace ? " " : $0 }.filter {
            $0 == " " || !($0.properties.generalCategory == .control || $0.properties.generalCategory == .format && $0 != "\u{200d}")
        }))
        let line = visible.split(separator: " ").joined(separator: " ")
        return line.count <= limit ? line : line.prefix(limit - 1) + "…"
    }
}
