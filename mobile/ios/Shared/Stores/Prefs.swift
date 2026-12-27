import Foundation
import Observation

/// Choices that belong to this phone, kept in UserDefaults. What the desktop app has too is in
/// `AppModel.settings`, with the mail.
@Observable final class Prefs {
    enum AfterDone: String, CaseIterable { case list, next }

    enum NotifyScope: String, CaseIterable {
        case all
        /// People and login codes.
        case important
        case none
    }

    /// A reply to use again: its paragraphs, one per line.
    struct Template: Hashable, Identifiable {
        var id = UUID().uuidString
        var name: String
        var text: String { didSet { if text != oldValue { html = nil } } }
        /// As the desktop app wrote it, with its formatting: kept for as long as the text stays the same.
        var html: String?
    }

    @ObservationIgnored let store: UserDefaults

    /// Lines of the message shown under the subject, 0 to 2.
    var previewLines: Int { didSet { store.set(previewLines, forKey: "previewLines") } }
    /// Swiping a row to the left: all the way, and the button beside it.
    var swipeLeftFull: SwipeAction { didSet { store.set(swipeLeftFull.rawValue, forKey: "swipeLeftFull") } }
    var swipeLeftSecond: SwipeAction { didSet { store.set(swipeLeftSecond.rawValue, forKey: "swipeLeftSecond") } }
    /// Swiping it to the right.
    var swipeRightFull: SwipeAction { didSet { store.set(swipeRightFull.rawValue, forKey: "swipeRightFull") } }
    var swipeRightSecond: SwipeAction { didSet { store.set(swipeRightSecond.rawValue, forKey: "swipeRightSecond") } }
    /// Where the reader goes once its message is archived, deleted or moved.
    var afterDone: AfterDone { didSet { store.set(afterDone.rawValue, forKey: "afterDone") } }
    /// The unread count on the app's icon.
    var badge: Bool { didSet { store.set(badge, forKey: "badge") } }
    /// Mailboxes that notify about less than everything.
    var notifyScopes: [String: NotifyScope] { didSet { store.set(notifyScopes.mapValues(\.rawValue), forKey: "notifyScopes") } }
    /// Ask for Face ID when the app opens.
    var lock: Bool { didSet { store.set(lock, forKey: "lock") } }
    /// Minutes away from the app before it locks.
    var autoLockMinutes: Int { didSet { store.set(autoLockMinutes, forKey: "autoLockMinutes") } }
    /// The mailbox new messages go out from; `nil` uses the one being read.
    var defaultFrom: String? { didSet { store.set(defaultFrom, forKey: "defaultFrom") } }
    var addsSignature: Bool { didSet { store.set(addsSignature, forKey: "addsSignature") } }
    /// Kept with the mail (`AppModel` loads and saves them).
    var templates: [Template] = [] { didSet { if templates != oldValue { saveTemplates?(templates) } } }
    @ObservationIgnored var saveTemplates: (([Template]) -> Void)?
    var recentSearches: [String] { didSet { store.set(recentSearches, forKey: "recentSearches") } }

    init(store: UserDefaults = .standard) {
        self.store = store
        func choice<T: RawRepresentable<String>>(_ key: String, _ fallback: T) -> T {
            store.string(forKey: key).flatMap(T.init(rawValue:)) ?? fallback
        }
        previewLines = store.object(forKey: "previewLines") as? Int ?? 1
        swipeLeftFull = choice("swipeLeftFull", .trash)
        swipeLeftSecond = choice("swipeLeftSecond", .archive)
        swipeRightFull = choice("swipeRightFull", .read)
        swipeRightSecond = choice("swipeRightSecond", .snooze)
        afterDone = choice("afterDone", .list)
        badge = store.object(forKey: "badge") as? Bool ?? true
        notifyScopes = (store.dictionary(forKey: "notifyScopes") as? [String: String] ?? [:]).compactMapValues(NotifyScope.init)
        lock = store.bool(forKey: "lock")
        autoLockMinutes = store.object(forKey: "autoLockMinutes") as? Int ?? 1
        defaultFrom = store.string(forKey: "defaultFrom")
        addsSignature = store.object(forKey: "addsSignature") as? Bool ?? true
        recentSearches = store.stringArray(forKey: "recentSearches") ?? []
    }
}

extension Prefs {
    /// The templates as they are saved already.
    func show(_ saved: [Template]) {
        let save = saveTemplates
        saveTemplates = nil
        templates = saved
        saveTemplates = save
    }
}

/// The desktop app's format: a list of id, name and HTML.
nonisolated extension Prefs.Template {
    static let key = "composeTemplates.v1"

    private struct Saved: Codable {
        var id: String
        var name: String
        var html: String
    }

    static func list(json: String) -> [Prefs.Template] {
        let saved = (try? JSONDecoder().decode([Saved].self, from: Data(json.utf8))) ?? []
        return saved.map { Prefs.Template(id: $0.id, name: $0.name, text: text(html: $0.html), html: $0.html) }
    }

    static func json(_ templates: [Prefs.Template]) -> String {
        let saved = templates.map { Saved(id: $0.id, name: $0.name, html: $0.html ?? html(text: $0.text)) }
        return (try? JSONEncoder().encode(saved)).map { String(decoding: $0, as: UTF8.self) } ?? "[]"
    }

    private static func html(text: String) -> String {
        text.split(separator: "\n", omittingEmptySubsequences: false).map { line in
            let escaped = line.replacing("&", with: "&amp;").replacing("<", with: "&lt;").replacing(">", with: "&gt;")
            return "<p>\(escaped.isEmpty ? "<br>" : escaped)</p>"
        }.joined()
    }

    private static func text(html: String) -> String {
        let lines = html
            .replacing(#/<p[^>]*>\s*<br\s*/?>\s*</p>/#.ignoresCase(), with: "\n")
            .replacing(#/<br\s*/?>|</(p|div|li|h[1-6]|blockquote)>/#.ignoresCase(), with: "\n")
            .replacing(#/<li[^>]*>/#.ignoresCase(), with: "• ")
            .replacing(#/<[^>]+>/#, with: "")
        return [("&nbsp;", " "), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&amp;", "&")]
            .reduce(lines) { $0.replacing($1.0, with: $1.1) }
            .trimmingCharacters(in: .newlines)
    }
}
