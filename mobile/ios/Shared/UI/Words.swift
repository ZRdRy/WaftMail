import Foundation

/// Words that Chinese writes the same way for two things while other languages need two words.
/// The plain text in the code is the action ("翻译", translate); here is the other meaning.
nonisolated enum Words {
    static let translation = LocalizedStringResource("word.translation", defaultValue: "翻译", comment: "The noun, as the title of a page or a sheet")
    static let starred = LocalizedStringResource("word.starred", defaultValue: "星标", comment: "The list of the messages with a star")
    static let snoozed = LocalizedStringResource("word.snoozed", defaultValue: "稍后处理", comment: "The list of the messages that come back later")
    static let unread = LocalizedStringResource("word.unread", defaultValue: "未读", comment: "Several messages, as a filter of a list")
    static let display = LocalizedStringResource("word.display", defaultValue: "显示", comment: "The noun, above a group of settings")
    static let address = LocalizedStringResource("word.address", defaultValue: "邮箱", comment: "In front of the field for an e-mail address")
    static let toMe = LocalizedStringResource("word.toMe", defaultValue: "我", comment: "The user among those a message goes to")
    static let oneMessage = LocalizedStringResource("word.message", defaultValue: "邮件", comment: "The name of a file with one message")
    static let oneAttachment = LocalizedStringResource("word.attachment", defaultValue: "附件", comment: "The name of a file without a name")
}
