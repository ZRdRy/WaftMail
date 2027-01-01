import Foundation

// Types the phone adds to the mail code's own (Models.swift).

nonisolated extension Date {
    init(ms: Int) { self.init(timeIntervalSince1970: Double(ms) / 1000) }
    var ms: Int { Int((timeIntervalSince1970 * 1000).rounded()) }
}

/// The mailbox views the mail code knows. Labels and the user's own folders are `label`.
nonisolated enum FolderRole: String, Codable, Hashable, Sendable {
    case inbox, starred, snoozed, sent, drafts, archive, spam, trash, label
}

/// What a list asks for (`list_threads`).
nonisolated struct ThreadQuery: Codable, Hashable, Sendable {
    struct Cursor: Codable, Hashable, Sendable {
        var lastDate: Int
        var id: String
    }

    var accountId: String?
    var folderRole: String
    var folderId: String?
    var onlyUnread = false
    var hasAttachment = false
    var limit = 100
    var before: Cursor?
    /// `reply`, or one of the category ids.
    var triage: String?
    var threadIds: [String]?

    func after(_ last: ThreadSummary) -> ThreadQuery {
        var next = self
        next.before = Cursor(lastDate: last.lastDate, id: last.id)
        return next
    }
}

/// A change to whole conversations (`mutate_threads`).
nonisolated enum ThreadChange: Encodable, Hashable, Sendable {
    /// `unarchive`, `restore` and `notSpam` bring each message back to the folder it was in, which
    /// is not always the inbox.
    case archive, unarchive, moveToInbox, trash, restore, spam, notSpam, read, unread, star, unstar, unsnooze
    case snooze(until: Int)
    case move(folderId: String)

    private enum Key: String, CodingKey { case action, until, folderId }

    func encode(to encoder: Encoder) throws {
        var box = encoder.container(keyedBy: Key.self)
        switch self {
        case .archive: try box.encode("archive", forKey: .action)
        case .unarchive: try box.encode("unarchive", forKey: .action)
        case .moveToInbox: try box.encode("moveToInbox", forKey: .action)
        case .trash: try box.encode("trash", forKey: .action)
        case .restore: try box.encode("restore", forKey: .action)
        case .spam: try box.encode("spam", forKey: .action)
        case .notSpam: try box.encode("notSpam", forKey: .action)
        case .read: try box.encode("read", forKey: .action)
        case .unread: try box.encode("unread", forKey: .action)
        case .star: try box.encode("star", forKey: .action)
        case .unstar: try box.encode("unstar", forKey: .action)
        case .unsnooze: try box.encode("unsnooze", forKey: .action)
        case .snooze(let until):
            try box.encode("snooze", forKey: .action)
            try box.encode(until, forKey: .until)
        case .move(let folderId):
            try box.encode("move", forKey: .action)
            try box.encode(folderId, forKey: .folderId)
        }
    }
}

/// A mail body made safe for a web view (`prepare_mail_html`).
nonisolated struct PreparedMail: Codable, Hashable, Sendable {
    var html: String
    /// The colours of its own `<body>`, which is not part of the HTML.
    var pageStyle = ""
    /// It is a page of the kind that is laid out by the standard.
    var isStandard = false
    /// Remote images it wants to load; while they are blocked, none of them can.
    var remoteImages: Int
    var trackers: Int
    /// Quoted history is in elements of the class `waftmail-quote-block`.
    var hasQuotes = false
    /// The mail has a look of its own for the dark appearance.
    var declaresDarkScheme = false
}

nonisolated struct SavedFile: Codable, Hashable, Sendable {
    var path: String
    var name: String
}

/// How a mailing list lets the reader go.
nonisolated enum UnsubscribeWay: String, Codable, Hashable, Sendable {
    case oneClick, page, mail
}

/// What is left to do after asking to unsubscribe.
nonisolated enum UnsubscribeOutcome: Decodable, Hashable, Sendable {
    case unsubscribed
    case openPage(url: String, oneClickFailed: Bool)
    case composeMail(to: [String], subject: String, body: String)

    private enum Key: String, CodingKey { case kind, url, oneClickFailed, to, subject, body }

    init(from decoder: Decoder) throws {
        let box = try decoder.container(keyedBy: Key.self)
        switch try box.decode(String.self, forKey: .kind) {
        case "openPage":
            self = .openPage(url: try box.decode(String.self, forKey: .url), oneClickFailed: try box.decode(Bool.self, forKey: .oneClickFailed))
        case "composeMail":
            self = .composeMail(to: try box.decode([String].self, forKey: .to), subject: try box.decode(String.self, forKey: .subject), body: try box.decode(String.self, forKey: .body))
        default:
            self = .unsubscribed
        }
    }
}

/// What discarding drafts did, with what is needed to take it back.
nonisolated struct DiscardedDrafts: Codable, Hashable, Sendable {
    /// Drafts written in Waft; saving one again brings it back.
    var requests: [ComposeRequest]
    var trashedMessages: [String]
    var trashedThreads: [String]
}

/// What went wrong with an AI request.
nonisolated struct AiFailure: Codable, Hashable, Sendable {
    enum Kind: String, Codable, Sendable {
        case setup, key, quota, model, region, refused, timeout, network, server, rejected, output, cancelled, app
        case rateLimited = "rate_limited"
        case tooLong = "too_long"
    }

    var kind: Kind
    var message: String
    /// The service's own words.
    var detail: String
}

/// Something the mail code reports on its own.
nonisolated enum CoreEvent: Sendable {
    case syncStatus(SyncStatusPayload)
    /// `nil`: anything may have changed.
    case dataChanged(DataChange?)
    case delivery(SendResponse)
    case newMail(NewMail)
    case todosChanged
    case decisionStatus
    /// A login code or link that just arrived.
    case signIn(SignInNotch)
    case openURL(URL)
    case openFile(URL)
    case aiConfigChanged
    case accountSyncChanged
    case iCloudChanged
    /// The mail templates came from another device.
    case templatesChanged
    /// `true` while iOS asks whether Waft may use the local network, then `false`.
    case localNetworkWaiting(Bool)
    /// Any other event, by name.
    case other(String)

    private struct Envelope<P: Decodable>: Decodable { var payload: P }
    private struct Name: Decodable { var name: String }
    private struct Link: Decodable { var url: String }
    private struct Path: Decodable { var path: String }

    init?(json: Data) {
        let decoder = JSONDecoder()
        guard let name = try? decoder.decode(Name.self, from: json).name else { return nil }
        func payload<P: Decodable>(_ type: P.Type) -> P? { try? decoder.decode(Envelope<P>.self, from: json).payload }
        switch name {
        case "sync-status":
            guard let status = payload(SyncStatusPayload.self) else { return nil }
            self = .syncStatus(status)
        case "data-changed":
            self = .dataChanged(payload(DataChange.self))
        case "delivery":
            guard let response = payload(SendResponse.self) else { return nil }
            self = .delivery(response)
        case "new-mail":
            guard let mail = payload(NewMail.self) else { return nil }
            self = .newMail(mail)
        case "sign-in-notch":
            guard let notch = payload(SignInNotch.self) else { return nil }
            self = .signIn(notch)
        case "open-url":
            guard let url = payload(Link.self).flatMap({ URL(string: $0.url) }) else { return nil }
            self = .openURL(url)
        case "open-file":
            guard let file = payload(Path.self) else { return nil }
            self = .openFile(URL(filePath: file.path))
        case "todos-changed": self = .todosChanged
        case "decision-status": self = .decisionStatus
        case "ai-config-changed": self = .aiConfigChanged
        case "account-sync-changed", "mail-credential-sync-changed": self = .accountSyncChanged
        case "icloud-changed": self = .iCloudChanged
        case "templates-changed": self = .templatesChanged
        case "local-network-waiting": self = .localNetworkWaiting(payload(Bool.self) == true)
        default: self = .other(name)
        }
    }
}

nonisolated extension AiReplySettings {
    /// What every new install starts with, in the interface language until the user edits it.
    static var standard: AiReplySettings {
        AiReplySettings(
            quickReplies: [
                AiReplyPreset(id: "confirm", label: String(localized: "礼貌确认"), prompt: String(localized: "礼貌确认收到并同意、配合推进")),
                AiReplyPreset(id: "followup", label: String(localized: "追问细节"), prompt: String(localized: "礼貌追问关键细节、时间节点或下一步行动")),
                AiReplyPreset(id: "thanks", label: String(localized: "真诚致谢"), prompt: String(localized: "真诚致谢并简洁收尾")),
                AiReplyPreset(id: "decline", label: String(localized: "委婉拒绝"), prompt: String(localized: "温和得体地婉拒或暂缓")),
            ],
            tones: [
                AiReplyPreset(id: "professional", label: String(localized: "专业得体"), prompt: String(localized: "专业、克制、礼貌")),
                AiReplyPreset(id: "concise", label: String(localized: "简明扼要"), prompt: String(localized: "简明扼要、直接切入重点")),
                AiReplyPreset(id: "friendly", label: String(localized: "亲切自然"), prompt: String(localized: "温暖自然、有人情味但保持得体")),
            ],
            defaultTone: "professional", guidance: ""
        )
    }
}
