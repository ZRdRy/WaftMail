import Observation
import SwiftUI

/// A question that must be answered before something happens. For what cannot be undone.
struct Question: Identifiable {
    let id = UUID()
    var title: LocalizedStringResource
    var text: LocalizedStringResource?
    var confirm: LocalizedStringResource
    var isDestructive = false
    /// A second way to say yes.
    var other: (title: LocalizedStringResource, run: () -> Void)?
    var run: () -> Void

    init(
        title: LocalizedStringResource, text: LocalizedStringResource? = nil, confirm: LocalizedStringResource,
        isDestructive: Bool = false, other: (title: LocalizedStringResource, run: () -> Void)? = nil, run: @escaping () -> Void
    ) {
        self.title = title
        self.text = text
        self.confirm = confirm
        self.isDestructive = isDestructive
        self.other = other
        self.run = run
    }
}

/// The short notes at the bottom of the screen, most with a way back, and the questions.
/// Both show above any sheet.
@Observable final class Toasts {
    struct Toast: Identifiable {
        let id = UUID()
        var text: LocalizedStringResource
        var icon: String
        var undoTitle: LocalizedStringResource
        var undo: (() -> Void)?
        /// Counts down in the note, for something that happens when time is up.
        var isCountdown: Bool
        var ends: Date
        var seconds: Double
        /// Runs when the note goes away without being undone.
        var onEnd: (() -> Void)?
    }

    private(set) var current: Toast?
    var question: Question?
    /// Where a page has room for the notes, in the window; see `holdsNotes`.
    fileprivate var rooms: [UUID: CGRect] = [:]
    @ObservationIgnored private var timer: Task<Void, Never>?

    /// `undo` puts a button on the note that takes back what it says.
    func show(
        _ text: LocalizedStringResource, icon: String = "checkmark", seconds: Double = 4.2,
        undoTitle: LocalizedStringResource = "撤销", undo: (() -> Void)? = nil
    ) {
        present(Toast(
            text: text, icon: icon, undoTitle: undoTitle, undo: undo, isCountdown: false,
            ends: .now.addingTimeInterval(seconds), seconds: seconds
        ))
    }

    /// A note whose button is the last chance: `onEnd` runs when it goes away without it.
    func show(
        _ text: LocalizedStringResource, icon: String = "checkmark", seconds: Double = 4.2,
        undoTitle: LocalizedStringResource = "撤销", undo: @escaping () -> Void, onEnd: @escaping () -> Void
    ) {
        present(Toast(
            text: text, icon: icon, undoTitle: undoTitle, undo: undo, isCountdown: false,
            ends: .now.addingTimeInterval(seconds), seconds: seconds, onEnd: onEnd
        ))
    }

    /// Counts down to something that can still be stopped. `onEnd` runs when it was not.
    func countDown(
        _ text: LocalizedStringResource, seconds: Double, undoTitle: LocalizedStringResource = "撤销",
        undo: @escaping () -> Void, onEnd: @escaping () -> Void
    ) {
        present(Toast(
            text: text, icon: "", undoTitle: undoTitle, undo: undo, isCountdown: true,
            ends: .now.addingTimeInterval(seconds), seconds: seconds, onEnd: onEnd
        ))
    }

    private func present(_ toast: Toast) {
        finish()
        withAnimation(.spring(response: 0.42, dampingFraction: 0.82)) { current = toast }
        AccessibilityNotification.Announcement(String(localized: toast.text)).post()
        timer = Task {
            try? await Task.sleep(for: .seconds(toast.seconds))
            if !Task.isCancelled, current?.id == toast.id { finish() }
        }
    }

    func show(error: any Error) {
        Haptic.warning()
        show("\(error.localizedDescription)", icon: "exclamationmark.circle", seconds: 6)
    }

    func ask(_ question: Question) { self.question = question }

    func undoCurrent() {
        guard let toast = current else { return }
        timer?.cancel()
        withAnimation(Motion.quick) { current = nil }
        Haptic.tap()
        toast.undo?()
    }

    /// Takes the note away; what was waiting for its end happens now.
    func finish() {
        timer?.cancel()
        guard let toast = current else { return }
        withAnimation(Motion.quick) { current = nil }
        toast.onEnd?()
    }
}

extension View {
    /// The notes stand at the bottom of this view while it is on the screen. For a page with
    /// buttons where they would be otherwise.
    func holdsNotes(_ holds: Bool = true) -> some View { modifier(NoteRoom(holds: holds)) }
}

private struct NoteRoom: ViewModifier {
    var holds: Bool
    @Environment(AppModel.self) private var app
    @State private var id = UUID()
    @State private var frame = CGRect.zero

    func body(content: Content) -> some View {
        content
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { frame = $0 }
            .onChange(of: holds ? frame : nil) { _, room in app.toasts.rooms[id] = room }
            // Another page may cover this one for a while.
            .onAppear { app.toasts.rooms[id] = holds ? frame : nil }
            .onDisappear { app.toasts.rooms[id] = nil }
    }
}

/// Draws the note at the bottom of the overlay window.
struct ToastLayer: View {
    @Environment(AppModel.self) private var app
    @State private var dragged: CGFloat = 0
    @State private var height: CGFloat = 48

    var body: some View {
        @Bindable var toasts = app.toasts
        GeometryReader { screen in
            let own = screen.frame(in: .global)
            let room = toasts.rooms.values.first?.offsetBy(dx: -own.minX, dy: -own.minY)
            let floor = room.map { $0.minX...$0.maxX } ?? Fold.floor(screen.size.width, fold: screen.fold)
            // The line it stands on, as the bars do: see `atBottomEdge`.
            let line = screen.size.height - 62 - (screen.safeAreaInsets.bottom > 0 ? -6 : 16)
            ZStack(alignment: .bottom) {
                Color.clear
                if let toast = toasts.current {
                    note(toast)
                        .overlayTouches()
                        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
                        .offset(y: dragged)
                        .gesture(DragGesture(minimumDistance: 6)
                            .onChanged { dragged = max(-6, $0.translation.height) }
                            .onEnded { drag in
                                if drag.predictedEndTranslation.height > 40 { toasts.finish() }
                                withAnimation(Motion.quick) { dragged = 0 }
                            })
                        .frame(maxWidth: 460)
                        .padding(.horizontal, 16)
                        .padding(.bottom, 62 + Self.rise(from: line, height: height, room: room, fold: screen.fold))
                        .atBottomEdge()
                        .transition((room == nil ? AnyTransition.move(edge: .bottom) : .offset(y: 30)).combined(with: .opacity))
                        .id(toast.id)
                }
            }
            .frame(width: floor.upperBound - floor.lowerBound)
            .offset(x: floor.lowerBound)
        }
        // This is always there, so the hinge is heard while the display is closed too.
        .onUnfolding { _ in }
        .alert(
            toasts.question.map { Text(plain: $0.title) } ?? Text(verbatim: ""),
            isPresented: Binding { toasts.question != nil } set: { if !$0 { toasts.question = nil } },
            presenting: toasts.question
        ) { question in
            Button(role: question.isDestructive ? .destructive : nil, action: question.run) { Text(question.confirm) }
            if let other = question.other { Button(action: other.run) { Text(other.title) } }
            Button("取消", role: .cancel) {}
        } message: { question in
            if let text = question.text { Text(plain: text) }
        }
    }

    /// How far above its line a note stands: at the bottom of the room that a page has for it, and
    /// above a fold that it would lie on.
    static func rise(from line: CGFloat, height: CGFloat, room: CGRect? = nil, fold: Fold? = nil) -> CGFloat {
        let bottom = room.map { $0.maxY - 10 } ?? line
        guard let fold, fold.isBent, !fold.isUpright, bottom > fold.frame.minY, bottom - height < fold.frame.maxY else { return line - bottom }
        return line - fold.frame.minY + 8
    }

    private func note(_ toast: Toasts.Toast) -> some View {
        HStack(spacing: 10) {
            if toast.isCountdown {
                CountdownRing(ends: toast.ends, seconds: toast.seconds)
            } else {
                Image(systemName: toast.icon).font(.system(size: 17, weight: .medium)).foregroundStyle(Color(hex: 0x9cc4ff))
            }
            Text(plain: toast.text).font(15.5).lineLimit(toast.undo == nil ? 3 : 2).padding(.trailing, toast.undo == nil ? 10 : 0)
            if toast.undo != nil {
                Button { app.toasts.undoCurrent() } label: {
                    Text(toast.undoTitle)
                        .font(15.5, .semibold)
                        .fixedSize()
                        .padding(.horizontal, 16)
                        .frame(height: 34)
                        .background(.white.opacity(0.15), in: .capsule)
                        .contentShape(.rect)
                }
                .buttonStyle(.pressable)
            }
        }
        .foregroundStyle(.white)
        .padding(.leading, 16)
        .padding(.trailing, 8)
        .frame(minHeight: 48)
        .background(Color(light: Color(hex: 0x1e212a, opacity: 0.94), dark: Color(hex: 0x3a3e4a, opacity: 0.96)), in: .rect(cornerRadius: 24, style: .continuous))
        .shadow(color: Color(hex: 0x080e22, opacity: 0.3), radius: 17, y: 12)
    }
}

/// Seconds left, inside a ring that empties.
struct CountdownRing: View {
    var ends: Date
    var seconds: Double

    var body: some View {
        TimelineView(.animation(minimumInterval: 1 / 30)) { timeline in
            let left = max(0, ends.timeIntervalSince(timeline.date))
            ZStack {
                Circle().stroke(.white.opacity(0.2), lineWidth: 2.6)
                Circle().trim(from: 0, to: left / max(seconds, 0.1))
                    .stroke(Color(hex: 0x7fb6ff), style: StrokeStyle(lineWidth: 2.6, lineCap: .round))
                    .rotationEffect(.degrees(-90))
                Text(Int(left.rounded(.up)), format: .number).font(.system(size: 12, weight: .semibold)).monospacedDigit()
            }
            .frame(width: 25, height: 25)
        }
    }
}
