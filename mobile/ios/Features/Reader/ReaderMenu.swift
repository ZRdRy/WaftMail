import SwiftUI

/// What the pages around a conversation ask its page to do.
struct ReaderActions {
    /// Goes on from this conversation, then does what was asked.
    var leave: (@escaping () -> Void) -> Void
    /// Does something that may take the conversation away; the page goes on if it did.
    var perform: (() -> Void) -> Void
    var find: () -> Void
    var showSource: (MessageDetail) -> Void
}

/// Everything that can be done with a conversation, behind the "more" button. What is about
/// one message is about the latest.
struct ReaderMenu: View {
    @Environment(AppModel.self) private var app
    let conversation: Conversation
    let thread: ThreadSummary
    let latest: MessageDetail
    let list: MailingList?
    var actions: ReaderActions

    private var translation: MailTranslation { conversation.translation(of: latest) }
    private var mail: MailBody { conversation.body(of: latest) }

    var body: some View {
        ControlGroup {
            if !latest.isDraft {
                Button("全部回复", systemImage: "arrowshape.turn.up.left.2") { app.reply(to: latest, all: true) }
                Button("转发", systemImage: "arrowshape.turn.up.right") { app.forward(latest) }
            }
            Button("未读", systemImage: "envelope.badge") { actions.leave { app.mail.setRead([thread], false) } }
        }
        Section {
            translate
            let isKnown = !conversation.todos.isEmpty
            Button(isKnown ? "重新提取待办" : "提取待办", systemImage: "checklist") { app.extractTodos(from: latest, known: isKnown) }
        }
        Section {
            if !thread.isSpam, !thread.isTrash { FilingMenu(thread: thread) }
            Button("移动到…", systemImage: "folder") { app.router.present(.move([thread])) }
            if thread.isSpam {
                Button("不是垃圾邮件", systemImage: "tray") { actions.leave { app.mail.notSpam([thread]) } }
            } else {
                Button("移入垃圾邮件", systemImage: "exclamationmark.shield") { actions.leave { app.mail.spam([thread]) } }
            }
        }
        Section {
            Button("在邮件里查找", systemImage: "magnifyingglass", action: actions.find)
            TextSizeMenu()
            Menu("导出与打印", systemImage: "printer") { ExportItems(message: latest, mail: mail, actions: actions) }
            DarkenItem(mail: mail)
        }
        if let list {
            Section {
                Button("退订", systemImage: "bell.slash", role: .destructive) { list.leave(thread: thread, in: app, actions: actions) }
            }
        }
    }

    @ViewBuilder private var translate: some View {
        if translation.language == nil {
            let isEnglish = Languages.isSame(translation.target, "en")
            Button(isEnglish ? "翻译" : "翻译成英文", systemImage: "translate") {
                app.router.present(.sentence(mail.content.text, messageId: latest.id, language: isEnglish ? nil : "en"))
            }
            .disabled(mail.content.text.isEmpty)
        } else if translation.state == .original {
            Button("翻译成\(Languages.name(translation.target) ?? "")", systemImage: "translate") { translation.translate(app) }
        } else {
            Button("显示原文", systemImage: "translate") { translation.showOriginal() }
        }
    }
}

/// The labels of the mailbox, and the categories where mail is sorted. A conversation is in one
/// label at a time: choosing another moves it there.
private struct FilingMenu: View {
    @Environment(AppModel.self) private var app
    let thread: ThreadSummary

    var body: some View {
        let labels = app.labels(of: thread.accountId).filter { !$0.isSystem }
        let isSorted = thread.triageCategory != nil || thread.needsReply || app.triage.reply > 0 || !app.triage.categories.isEmpty
        // Longer lists have a search field, behind 移动到….
        let showsLabels = !labels.isEmpty && labels.count <= 30
        if showsLabels || isSorted {
            Menu("分类与标签", systemImage: "tag") {
                if showsLabels { Section { ForEach(labels) { label in labelItem(label) } } }
                if isSorted {
                    Section {
                        choice(MailCategory.reply.name, isOn: thread.needsReply) { app.mail.setNeedsReply([thread], !thread.needsReply) }
                    }
                    Section {
                        ForEach(MailCategory.all) { category in
                            choice(category.name, isOn: thread.triageCategory == category.id) {
                                if thread.triageCategory != category.id { app.mail.setCategory([thread], category) }
                            }
                        }
                    }
                }
            }
        }
    }

    private func labelItem(_ label: Folder) -> some View {
        let isOn = thread.folderId == label.id || thread.labels.contains(label.remoteName)
        return Toggle(isOn: Binding { isOn } set: { _ in
            let options = MoveTargets.options(for: [thread], folders: app.folders, accounts: app.accounts)
            guard let option = options.first(where: { $0.destination == .folder([thread.accountId: label.id]) }) else { return }
            app.mail.move([thread], to: option)
        }) {
            Label { Text(verbatim: label.name) } icon: { Image(uiImage: Self.dot(Color(css: label.color) ?? .brand)) }
        }
    }

    private func choice(_ name: String, isOn: Bool, run: @escaping () -> Void) -> some View {
        Toggle(isOn: Binding { isOn } set: { _ in run() }) { Text(verbatim: name) }
    }

    private static func dot(_ color: Color) -> UIImage {
        let symbol = UIImage(systemName: "circle.fill", withConfiguration: UIImage.SymbolConfiguration(pointSize: 11))
        return symbol?.withTintColor(UIColor(color), renderingMode: .alwaysOriginal) ?? UIImage()
    }
}

/// The size of the text in mail, the same setting as in the settings.
private struct TextSizeMenu: View {
    @Environment(AppModel.self) private var app
    private static let sizes = [0.9, 1, 1.1, 1.25]

    var body: some View {
        let zoom = app.settings.textZoom
        Menu("文字大小", systemImage: "textformat.size") {
            ControlGroup {
                Button("缩小", systemImage: "textformat.size.smaller") { set(Self.sizes.last { $0 < zoom - 0.01 }) }
                    .disabled(zoom <= Self.sizes[0])
                Button("放大", systemImage: "textformat.size.larger") { set(Self.sizes.first { $0 > zoom + 0.01 }) }
                    .disabled(zoom >= Self.sizes[3])
            }
            .menuActionDismissBehavior(.disabled)
        }
    }

    private func set(_ zoom: Double?) {
        guard let zoom else { return }
        Haptic.tick()
        app.updateSettings { $0.textZoom = zoom }
    }
}

/// Designed mail can keep its white sheet in the dark, or be darkened, one mail at a time.
private struct DarkenItem: View {
    @Environment(AppModel.self) private var app
    @Environment(\.colorScheme) private var colorScheme
    let mail: MailBody

    var body: some View {
        if mail.isSheet, colorScheme == .dark {
            let isDarkened = mail.isDarkened ?? app.settings.darkenMessages
            Button(isDarkened ? "深色下保持原色" : "深色下调暗这封", systemImage: "circle.lefthalf.filled") { mail.isDarkened = !isDarkened }
        }
    }
}

/// Ways to keep a message outside Waft, or to look at how it was sent.
struct ExportItems: View {
    @Environment(AppModel.self) private var app
    let message: MessageDetail
    let mail: MailBody
    var actions: ReaderActions

    var body: some View {
        Button("打印或存为 PDF", systemImage: "printer") { MailPrinter.print(mail, in: app) }
        Button("下载 .eml 原件", systemImage: "arrow.down.doc") { MailExport.saveOriginal(message, in: app) }
        Button("导出正文", systemImage: "doc.text") { MailExport.saveText(mail, in: app) }
        Button("拷贝邮件信息", systemImage: "square.on.square") { MailExport.copyFacts(message, in: app) }
        Button("查看原始邮件", systemImage: "chevron.left.forwardslash.chevron.right") { actions.showSource(message) }
    }
}

/// The entries for one message of a conversation, on a long press.
struct MessageMenu: View {
    @Environment(AppModel.self) private var app
    let message: MessageDetail
    let mail: MailBody
    var actions: ReaderActions

    var body: some View {
        if message.isDraft {
            Button("继续写", systemImage: "square.and.pencil") { app.router.compose(.draft(messageId: message.id)) }
        } else {
            Button("回复", systemImage: "arrowshape.turn.up.left") { app.reply(to: message, all: false) }
            Button("全部回复", systemImage: "arrowshape.turn.up.left.2") { app.reply(to: message, all: true) }
            Button("转发", systemImage: "arrowshape.turn.up.right") { app.forward(message) }
            if message.isSent { Button("再次编辑", systemImage: "square.and.pencil") { app.editAgain(message) } }
            Divider()
            Menu("导出与打印", systemImage: "printer") { ExportItems(message: message, mail: mail, actions: actions) }
            if !message.isSent, !message.isSpam {
                Button("移入垃圾邮件", systemImage: "exclamationmark.shield") { actions.perform { app.mail.spam(message) } }
            }
        }
    }
}

extension AppModel {
    func reply(to message: MessageDetail, all: Bool) {
        router.compose(.reply(threadId: message.threadId, messageId: message.id, all: all, spam: message.isSpam))
    }

    func forward(_ message: MessageDetail) {
        router.compose(.forward(threadId: message.threadId, messageId: message.id, spam: message.isSpam))
    }

    /// Writes a sent message anew, with its people, words and files, apart from its conversation.
    func editAgain(_ message: MessageDetail) {
        // What was not delivered is still a draft of its own.
        if let state = message.localState, state != "queued" {
            return router.compose(.draft(messageId: message.id, confirmUncertain: state == "uncertain"))
        }
        attempt {
            var body = MessageBody(htmlBody: message.htmlBody, textBody: message.textBody, inlinePreviews: [:])
            if body.htmlBody.isEmpty, body.textBody.isEmpty, let version = message.bodyVersion {
                body = try await self.core.body(of: message.id, version: version) ?? body
            }
            if !message.attachments.isEmpty { self.toasts.show("正在准备原附件…", icon: "paperclip", seconds: 30) }
            defer { if !message.attachments.isEmpty { self.toasts.finish() } }
            let files = message.attachments.isEmpty ? [] : try await self.core.forwardAttachments(message.id)
            self.router.compose(.restored(ComposeRequest(
                accountId: message.accountId, to: message.to.map(\.email), cc: message.cc.map(\.email), bcc: message.bcc.map(\.email),
                subject: message.subject, htmlBody: body.htmlBody, textBody: body.textBody, attachments: files
            )))
        }
    }
}
