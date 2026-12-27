import SwiftUI

/// The keys of a hardware keyboard. The single letters are those of the desktop app and work as long
/// as nothing is being typed. Together with ⌘ they are the usual ones of mail programs, in the menus.
nonisolated enum Shortcut: Hashable, CaseIterable {
    case next, previous, archive, snooze, unread, star, translate
    case reply, replyAll, forward, aiReply, trash, compose, search
    case move, spam, find, send, receive, settings, inbox, starred, later, todos

    /// On a button of the page: `.shortcut(.archive)`.
    var key: KeyboardShortcut? {
        func letter(_ key: KeyEquivalent) -> KeyboardShortcut { KeyboardShortcut(key, modifiers: []) }
        return switch self {
        case .next: letter("j")
        case .previous: letter("k")
        case .archive: letter("e")
        case .snooze: letter("h")
        case .unread: letter("u")
        case .star: letter("s")
        case .translate: letter("t")
        case .reply: letter("r")
        case .replyAll: letter("a")
        case .forward: letter("f")
        case .aiReply: letter("g")
        case .trash: letter("#")
        case .compose: letter("c")
        case .search: KeyboardShortcut("k")
        case .move, .spam, .find, .send, .receive, .settings, .inbox, .starred, .later, .todos: nil
        }
    }

    /// In the menus.
    var menuKey: KeyboardShortcut? {
        switch self {
        case .compose: KeyboardShortcut("n")
        case .receive: KeyboardShortcut("n", modifiers: [.shift, .command])
        case .settings: KeyboardShortcut(",")
        case .search: KeyboardShortcut("f", modifiers: [.option, .command])
        case .find: KeyboardShortcut("f")
        case .inbox: KeyboardShortcut("1")
        case .starred: KeyboardShortcut("2")
        case .later: KeyboardShortcut("3")
        case .todos: KeyboardShortcut("4")
        case .previous: KeyboardShortcut(.upArrow)
        case .next: KeyboardShortcut(.downArrow)
        case .send: KeyboardShortcut("d", modifiers: [.shift, .command])
        case .reply: KeyboardShortcut("r")
        case .replyAll: KeyboardShortcut("r", modifiers: [.shift, .command])
        case .forward: KeyboardShortcut("f", modifiers: [.shift, .command])
        case .archive: KeyboardShortcut("a", modifiers: [.control, .command])
        case .unread: KeyboardShortcut("u", modifiers: [.shift, .command])
        case .star: KeyboardShortcut("l", modifiers: [.shift, .command])
        case .spam: KeyboardShortcut("j", modifiers: [.shift, .command])
        case .trash: KeyboardShortcut(.delete)
        case .snooze, .move, .aiReply, .translate: nil
        }
    }

    /// How the settings show them: the letters, and what is good to know of the others.
    static let letters: [(name: LocalizedStringResource, keys: String)] = [
        ("下一封 / 上一封", "J / K"),
        ("归档", "E"),
        ("稍后处理", "H"),
        ("标为未读", "U"),
        ("星标", "S"),
        ("翻译", "T"),
        ("回复 / 全部 / 转发", "R / A / F"),
        ("AI 回复", "G"),
        ("删除", "#"),
        ("写新邮件", "C"),
    ]
    static let combinations: [(name: LocalizedStringResource, keys: String)] = [
        ("搜索", "⌘ K"),
        ("在邮件里查找", "⌘ F"),
        ("发送", "⌘ ↩"),
        ("立即收信", "⇧⌘ N"),
        ("移入垃圾邮件", "⇧⌘ J"),
        ("收件箱 / 星标 / 稍后 / 待办", "⌘ 1–4"),
        ("设置", "⌘ ,"),
    ]
}

extension View {
    func shortcut(_ shortcut: Shortcut) -> some View { keyboardShortcut(shortcut.key) }
}

// MARK: - What the menus act on

/// The pages in view that the menus are about. Values of the focused scene would do the same, but
/// go away with every note that is shown above the pages.
@Observable final class OpenPages {
    static let shared = OpenPages()

    var letter: OpenLetter?
    var message: OpenMessage?
}

/// The letter on show and what can be done with it now, given by its page.
struct OpenLetter: Equatable, Identifiable {
    /// The page it is on.
    let id: ObjectIdentifier
    var thread: ThreadSummary
    /// What each thing is called with this letter.
    var deeds: [Shortcut: LocalizedStringKey]
    let run: (Shortcut) -> Void

    static func == (one: Self, other: Self) -> Bool { one.id == other.id && one.thread == other.thread && one.deeds == other.deeds }
}

/// The message that is being written, given by its page.
struct OpenMessage: Equatable, Identifiable {
    let id: ObjectIdentifier
    var canSend: Bool
    let send: () -> Void

    static func == (one: Self, other: Self) -> Bool { one.id == other.id && one.canSend == other.canSend }
}

extension View {
    /// Gives what this page has to the menus, as long as it has it.
    func offers<Offer: Equatable & Identifiable>(_ offer: Offer?, as place: ReferenceWritableKeyPath<OpenPages, Offer?>) -> some View {
        modifier(Offering(offer: offer, place: place))
    }
}

private struct Offering<Offer: Equatable & Identifiable>: ViewModifier {
    let offer: Offer?
    let place: ReferenceWritableKeyPath<OpenPages, Offer?>
    @State private var given: Offer.ID?

    func body(content: Content) -> some View {
        content
            .onAppear { give(offer) }
            .onChange(of: offer) { give(offer) }
            .onDisappear { give(nil) }
    }

    private func give(_ offer: Offer?) {
        // Another page may have come in its place already.
        if offer != nil || OpenPages.shared[keyPath: place]?.id == given { OpenPages.shared[keyPath: place] = offer }
        given = offer?.id
    }
}
