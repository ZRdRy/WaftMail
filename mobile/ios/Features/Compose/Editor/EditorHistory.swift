import UIKit

/// Undo for the editor. It keeps whole states of the text, one for each run of typing and one for
/// each command, because lines carry more than the system's own undo knows about.
final class EditorHistory {
    struct State {
        var text: NSAttributedString
        var tail: LineStyle
        var selection: NSRange
        /// The original below the text, which can be moved into it.
        var original: KeptOriginal?

        func isSameText(as other: State) -> Bool { tail == other.tail && original == other.original && text.isEqual(to: other.text) }
    }

    enum Change: Equatable { case typing, deleting, command }

    var read: () -> State = { State(text: NSAttributedString(), tail: LineStyle(), selection: NSRange()) }
    var restore: (State) -> Void = { _ in }
    /// What ⌘Z, shaking and the three-finger gestures ask.
    private(set) lazy var manager: UndoManager = HistoryUndoManager(self)

    private var before: [State] = []
    private var after: [State] = []
    private var last: (change: Change, time: Date, position: Int)?
    private static let limit = 60

    var canUndo: Bool { !before.isEmpty }
    var canRedo: Bool { !after.isEmpty }

    /// Call before the text changes. Typing without a break is one step.
    func willChange(_ change: Change, at position: Int) {
        defer { last = (change, Date(), position) }
        if change != .command, let last, last.change == change, Date().timeIntervalSince(last.time) < 1.5, abs(last.position - position) <= 1 { return }
        after = []
        let state = read()
        // Announced twice, or announced and then nothing came of it.
        if let last = before.last, last.isSameText(as: state) { return }
        before.append(state)
        if before.count > Self.limit { before.removeFirst() }
    }

    /// Where typing goes on from here, so that the next letter belongs to the same step.
    func didChange(to position: Int) { last?.position = position }

    /// The next change starts a step of its own.
    func pause() { last = nil }

    func clear() { (before, after, last) = ([], [], nil) }

    func undo() {
        guard let state = before.popLast() else { return }
        after.append(read())
        restore(state)
        last = nil
    }

    func redo() {
        guard let state = after.popLast() else { return }
        before.append(read())
        restore(state)
        last = nil
    }
}

/// Answers the system with the editor's history. The steps that the text view wants to register
/// by itself are dropped.
private final class HistoryUndoManager: UndoManager {
    private weak var history: EditorHistory?

    init(_ history: EditorHistory) {
        self.history = history
        super.init()
        disableUndoRegistration()
    }

    override var canUndo: Bool { history?.canUndo ?? false }
    override var canRedo: Bool { history?.canRedo ?? false }
    override func undo() { history?.undo() }
    override func undoNestedGroup() { history?.undo() }
    override func redo() { history?.redo() }
    /// It would let the text view register its steps again.
    override func removeAllActions() {}
}
