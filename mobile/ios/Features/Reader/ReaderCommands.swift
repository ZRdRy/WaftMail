import SwiftUI

/// Gives the letter on show to the menus of an iPad and the keys of a keyboard.
struct ReaderCommands: ViewModifier {
    let ref: ThreadRef
    let stack: UUID?
    let conversation: Conversation
    let actions: ReaderActions
    /// A sheet of the reader's own is in front of it.
    let isCovered: Bool
    /// Whether there is another letter that way, and the way there.
    let canStep: (Int) -> Bool
    let step: (Int) -> Void
    @Environment(AppModel.self) private var app
    @State private var desk = Desk()

    func body(content: Content) -> some View {
        let letter = letter
        content
            .background { if let letter { Letters(letter: letter) } }
            .offers(letter, as: \.letter)
    }

    private var letter: OpenLetter? {
        guard !isCovered, app.router.isInView(.thread(ref), on: stack), app.router.above(stack) == nil,
              let deeds = ReaderDeeds(conversation, app: app, actions: actions) else { return desk.clear() }
        // While it is being answered, the answer is what counts.
        var all = stack != nil || app.router.writing == nil ? deeds.forMenus : [:]
        all[.find] = .init("在邮件里查找", run: actions.find)
        if canStep(-1) { all[.previous] = .init("上一封") { step(-1) } }
        if canStep(1) { all[.next] = .init("下一封") { step(1) } }
        return desk.show(deeds.thread, all)
    }
}

private struct Entry {
    var name: LocalizedStringKey
    var run: () -> Void

    init(_ name: LocalizedStringKey, run: @escaping () -> Void) { (self.name, self.run) = (name, run) }
}

/// What can be done with the letter on show. The system keeps the action a key or a menu had first,
/// when another letter was open: that one looks here for what it is about.
private final class Desk {
    private var deeds: [Shortcut: Entry] = [:]

    func show(_ thread: ThreadSummary, _ deeds: [Shortcut: Entry]) -> OpenLetter {
        self.deeds = deeds
        return OpenLetter(id: ObjectIdentifier(self), thread: thread, deeds: deeds.mapValues(\.name)) { [weak self] in self?.deeds[$0]?.run() }
    }

    func clear() -> OpenLetter? {
        deeds = [:]
        return nil
    }
}

/// The keys without ⌘. Not on the buttons that do the same: some of those are in a menu, where a key
/// is only heard while it is open.
private struct Letters: View {
    let letter: OpenLetter

    var body: some View {
        ForEach(Shortcut.allCases.filter { $0.key != nil && letter.deeds[$0] != nil }, id: \.self) { shortcut in
            Button("") { letter.run(shortcut) }.shortcut(shortcut)
        }
        .opacity(0)
        .accessibilityHidden(true)
    }
}

private extension ReaderDeeds {
    var forMenus: [Shortcut: Entry] {
        var deeds: [Shortcut: Entry] = [:]
        if let latest = conversation.latest, !latest.isDraft {
            deeds[.reply] = .init("回复") { reply() }
            deeds[.replyAll] = .init("全部回复") { reply(all: true) }
            deeds[.forward] = .init("转发") { forward() }
        }
        if let latest = conversation.latest {
            let translation = conversation.translation(of: latest)
            if translation.language != nil {
                deeds[.translate] = translation.state == .original
                    ? .init("翻译") { translation.translate(app) }
                    : .init("显示原文") { translation.showOriginal() }
            }
        }
        for deed in filing + [ownMail, aiReply].compactMap(\.self) { deeds[deed.shortcut] = .init(deed.name, run: deed.run) }
        deeds[.move] = .init("移动到…") { app.router.present(.move([thread])) }
        deeds[.unread] = .init("标为未读") { actions.leave { app.mail.setRead([thread], false) } }
        deeds[.star] = .init(thread.isStarred ? "取消星标" : "加星标") { app.mail.setStarred([thread], !thread.isStarred) }
        deeds[.spam] = .init(thread.isSpam ? "不是垃圾邮件" : "移入垃圾邮件") {
            actions.leave { thread.isSpam ? app.mail.notSpam([thread]) : app.mail.spam([thread]) }
        }
        return deeds
    }
}
