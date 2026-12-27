import UserNotifications

// What the app and the notification's own view for login codes (CodeNotice) both have to know.
// Compiled into both.

/// The kinds of notification, each with its own buttons.
nonisolated enum NoticeKind: String, CaseIterable {
    /// From somebody who can be answered.
    case person
    case letter
    /// A login code. CodeNotice draws it when it is pulled open.
    case code

    var actions: [NoticeAction] {
        switch self {
        case .person: [.reply, .archive, .read]
        case .letter: [.archive, .read]
        case .code: [.copy, .archive, .read]
        }
    }
}

nonisolated enum NoticeAction: String {
    case reply, archive, read
    /// Copies the code in the app, which comes to the front for it: from the background it could not.
    case copy
    /// The same button where the notification's own view is there and has copied the code itself.
    case copied

    /// What changes mail needs the owner of the phone, also on the lock screen.
    var button: UNNotificationAction {
        switch self {
        case .reply:
            UNTextInputNotificationAction(
                identifier: rawValue, title: String(localized: "回复"), options: .authenticationRequired,
                icon: UNNotificationActionIcon(systemImageName: "arrowshape.turn.up.left"),
                textInputButtonTitle: String(localized: "发送"), textInputPlaceholder: String(localized: "写回复")
            )
        case .archive:
            UNNotificationAction(
                identifier: rawValue, title: String(localized: "归档"), options: .authenticationRequired,
                icon: UNNotificationActionIcon(systemImageName: "archivebox")
            )
        case .read:
            UNNotificationAction(
                identifier: rawValue, title: String(localized: "标为已读"), options: .authenticationRequired,
                icon: UNNotificationActionIcon(systemImageName: "envelope.open")
            )
        case .copy, .copied:
            UNNotificationAction(
                identifier: rawValue, title: String(localized: "复制验证码"), options: self == .copy ? .foreground : [],
                icon: UNNotificationActionIcon(systemImageName: "doc.on.doc")
            )
        }
    }
}

/// What a notification carries besides its text.
nonisolated struct NoticeInfo {
    var thread: String?
    var message: String?
    var account: String?
    /// Only in the notification of a login code, whose text shows it too.
    var code: String?
    /// The code in groups.
    var readable: String?
    /// Only in the one about an answer that was not sent.
    var reply: String?
}

nonisolated extension NoticeInfo {
    init(_ userInfo: [AnyHashable: Any]) {
        func text(_ key: String) -> String? { userInfo[key] as? String }
        self.init(
            thread: text("thread"), message: text("message"), account: text("account"),
            code: text("code"), readable: text("readable"), reply: text("reply")
        )
    }

    var userInfo: [AnyHashable: Any] {
        ["thread": thread, "message": message, "account": account, "code": code, "readable": readable, "reply": reply].compactMapValues(\.self)
    }
}
