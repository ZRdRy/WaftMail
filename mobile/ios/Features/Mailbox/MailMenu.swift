import SwiftUI
import UIKit

extension ListPage {
    /// What can be done with a conversation where it is: on a long press, and behind the 更多
    /// button of a swiped row.
    func menu(for thread: ThreadSummary) -> UIMenu {
        if role == .drafts { return draftMenu(thread) }
        let mail = app.mail, router = app.router
        let spam = role == .spam

        var marks = [
            entry(thread.isUnread ? "标为已读" : "标为未读", icon: thread.isUnread ? "envelope.open" : "envelope") {
                mail.setRead([thread], thread.isUnread)
            },
            star(thread),
        ]
        if canSnooze(thread) { marks.append(entry("稍后处理…", icon: "clock") { router.present(.snooze([thread])) }) }

        var places: [UIMenuElement] = []
        let filing = filing(thread)
        if !filing.isEmpty { places.append(UIMenu(title: String(localized: "分类与标签"), image: UIImage(systemName: "tag"), children: filing)) }
        places.append(entry("移动到…", icon: "folder") { router.present(.move([thread])) })
        if canPutBack(thread) {
            places.append(entry(thread.isSpam && !thread.isTrash ? "不是垃圾邮件" : "移回收件箱", icon: "tray") { self.putBack([thread]) })
        } else if canArchive(thread) {
            places.append(entry("归档", icon: "archivebox") { self.archive([thread]) })
        }

        var ends: [UIMenuElement] = []
        if canReport(thread) { ends.append(entry("移入垃圾邮件", icon: "exclamationmark.shield") { self.spam([thread]) }) }
        if role != .trash { ends.append(entry("删除", icon: "trash", isDestructive: true) { self.trash([thread]) }) }

        let answers = [
            entry("回复", icon: "arrowshape.turn.up.left") { router.compose(.reply(threadId: thread.id, spam: spam)) },
            entry("全部回复", icon: "arrowshape.turn.up.left.2") { router.compose(.reply(threadId: thread.id, all: true, spam: spam)) },
            entry("转发", icon: "arrowshape.turn.up.right") { router.compose(.forward(threadId: thread.id, spam: spam)) },
        ]
        return UIMenu(children: [
            UIMenu(options: .displayInline, preferredElementSize: .medium, children: answers),
            part(marks), part(places), part(ends),
        ].filter { !$0.children.isEmpty })
    }

    private func draftMenu(_ thread: ThreadSummary) -> UIMenu {
        var parts = [part([entry("继续写", icon: "square.and.pencil") { self.continueWriting(thread) }, star(thread)])]
        if canDiscard(thread) { parts.append(part([entry("舍弃草稿", icon: "trash", isDestructive: true) { self.discard([thread]) }])) }
        return UIMenu(children: parts)
    }

    /// The labels of its mailbox, and the categories where mail is sorted. A conversation is in
    /// one label at a time: choosing another moves it there.
    private func filing(_ thread: ThreadSummary) -> [UIMenu] {
        guard ![.spam, .trash].contains(role) else { return [] }
        var parts: [UIMenu] = []
        let labels = app.labels(of: thread.accountId).filter { !$0.isSystem }
        // Longer lists have a search field, behind 移动到….
        if !labels.isEmpty, labels.count <= 30 {
            let options = MoveTargets.options(for: [thread], folders: app.folders, accounts: app.accounts)
            parts.append(part(labels.map { label in
                choice(label.name, dot: Color(css: label.color) ?? .brand, isOn: thread.folderId == label.id || thread.labels.contains(label.remoteName)) {
                    guard let option = options.first(where: { $0.destination == .folder([thread.accountId: label.id]) }) else { return }
                    self.app.mail.move([thread], to: option)
                }
            }))
        }
        let isSorted = thread.triageCategory != nil || thread.needsReply || app.triage.reply > 0 || !app.triage.categories.isEmpty
        if isSorted, thread.isInInbox {
            parts.append(part([
                choice(MailCategory.reply.name, isOn: thread.needsReply) { self.app.mail.setNeedsReply([thread], !thread.needsReply) },
            ]))
            parts.append(part(MailCategory.all.map { category in
                choice(category.name, isOn: thread.triageCategory == category.id) {
                    if thread.triageCategory != category.id { self.app.mail.setCategory([thread], category) }
                }
            }))
        }
        return parts
    }

    // MARK: Entries

    private func star(_ thread: ThreadSummary) -> UIAction {
        entry(thread.isStarred ? "取消星标" : "加星标", icon: thread.isStarred ? "star.slash" : "star") { self.star([thread], !thread.isStarred) }
    }

    private func entry(_ title: LocalizedStringResource, icon: String, isDestructive: Bool = false, run: @escaping () -> Void) -> UIAction {
        UIAction(title: String(localized: title), image: UIImage(systemName: icon), attributes: isDestructive ? .destructive : []) { _ in run() }
    }

    /// Something that is on or off: a label in its colour, a category.
    private func choice(_ title: String, dot: Color? = nil, isOn: Bool, run: @escaping () -> Void) -> UIAction {
        UIAction(title: title, image: dot.map { .dot($0) }, state: isOn ? .on : .off) { _ in run() }
    }

    /// Entries between two dividers.
    private func part(_ entries: [UIMenuElement]) -> UIMenu { UIMenu(options: .displayInline, children: entries) }
}

extension UIImage {
    /// The coloured dot of a label, for menus.
    static func dot(_ color: Color) -> UIImage {
        let symbol = UIImage(systemName: "circle.fill", withConfiguration: UIImage.SymbolConfiguration(pointSize: 11))
        return symbol?.withTintColor(UIColor(color), renderingMode: .alwaysOriginal) ?? UIImage()
    }
}
