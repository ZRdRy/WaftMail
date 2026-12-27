import Observation
import SwiftUI

/// Looks for words in a conversation: in its subject, then in its unfolded messages.
@Observable
final class MailSearch {
    private(set) var words = ""
    /// How many places the subject has, and each body.
    private var counts: [Int] = []
    /// The place shown now, counted over all of them.
    private(set) var current = 0
    @ObservationIgnored private var bodies: [MailBody] = []
    /// Brings the subject into view.
    @ObservationIgnored var showSubject: () -> Void = {}

    var total: Int { counts.reduce(0, +) }

    func look(for words: String, in conversation: Conversation) async {
        bodies = conversation.openBodies
        var counts = [Self.places(of: words, in: conversation.title).count]
        for body in bodies { counts.append(await body.find(words)) }
        guard !Task.isCancelled else { return }
        self.words = words
        self.counts = counts
        current = 0
        if total > 0 { await show() }
    }

    /// The subject with its places marked, in the colours they have in a mail.
    func marked(_ subject: String) -> AttributedString {
        var text = AttributedString(subject)
        for (number, place) in Self.places(of: words, in: subject).enumerated() {
            guard let range = Range(place, in: text) else { continue }
            text[range].backgroundColor = Color(hex: number == current ? 0xff9f2e : 0xffe28a)
            text[range].foregroundColor = Color(hex: 0x1c1400)
        }
        return text
    }

    private static func places(of words: String, in subject: String) -> [Range<String.Index>] {
        var places: [Range<String.Index>] = []
        while !words.isEmpty, let next = subject.range(
            of: words, options: [.caseInsensitive, .widthInsensitive], range: (places.last?.upperBound ?? subject.startIndex)..<subject.endIndex
        ) { places.append(next) }
        return places
    }

    func step(_ way: Int) {
        guard total > 0 else { return }
        current = (current + way + total) % total
        Task { await show() }
    }

    func end() {
        for body in bodies { Task { _ = await body.find("") } }
        words = ""
        bodies = []
        counts = []
    }

    private func show() async {
        var rest = current - (counts.first ?? 0)
        if rest < 0 { showSubject() }
        for (body, count) in zip(bodies, counts.dropFirst()) {
            let isHere = rest >= 0 && rest < count
            await body.goTo(isHere ? rest : nil)
            rest -= count
        }
    }
}

/// The bar that looks for words in a conversation, in place of the reader's own bar.
struct FindBar: View {
    @Environment(AppModel.self) private var app
    let conversation: Conversation
    let search: MailSearch
    var close: () -> Void

    @State private var words = ""
    @FocusState private var isTyping: Bool

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass").font(.system(size: 16, weight: .medium)).foregroundStyle(.ink3).accessibilityHidden(true)
            TextField("在这封邮件里查找", text: $words)
                .font(16)
                .focused($isTyping)
                .submitLabel(.search)
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
                .onSubmit {
                    search.step(1)
                    isTyping = true
                }
            // Nothing is said about new words before they were looked for.
            if !query.isEmpty, search.total > 0 || search.words == query {
                Text(search.total > 0 ? "\(search.current + 1)/\(search.total)" : "没有")
                    .font(14)
                    .monospacedDigit()
                    .foregroundStyle(.ink3)
                    .contentTransition(.numericText())
            }
            arrow("上一处", icon: "chevron.up", -1)
            arrow("下一处", icon: "chevron.down", 1)
            Button(action: close) {
                Text("完成").font(16, .semibold).foregroundStyle(.brandText).frame(minHeight: 44).padding(.horizontal, 10).contentShape(.rect)
            }
            .buttonStyle(.plain)
            .keyboardShortcut(.cancelAction)
        }
        .padding(.leading, 15)
        .padding(.trailing, 6)
        .frame(height: 50)
        .glassEffect(.regular.interactive(), in: .capsule)
        .padding(.horizontal, 12)
        .padding(.bottom, 10)
        .onAppear { isTyping = true }
        .onScene("find") { words = "灰度" }
        .onDisappear { search.end() }
        .task(id: Trigger(words: query, pages: conversation.openBodies.map(\.pages))) {
            // Every key counts, but not each needs its own search.
            try? await Task.sleep(for: .milliseconds(120))
            // One letter is in every message.
            if !Task.isCancelled, query.utf8.count > 1 { await conversation.unfold(with: query, in: app) }
            // Those unfolded just now start this anew as soon as they are drawn.
            if !conversation.openBodies.allSatisfy({ $0.isDrawn || $0.hasFailed }) { try? await Task.sleep(for: .seconds(1)) }
            guard !Task.isCancelled else { return }
            await search.look(for: query, in: conversation)
        }
    }

    private var query: String { words.trimmingCharacters(in: .whitespacesAndNewlines) }

    /// A page drawn anew has no marks yet.
    private struct Trigger: Equatable {
        var words: String
        var pages: [Int]
    }

    private func arrow(_ title: LocalizedStringKey, icon: String, _ way: Int) -> some View {
        Button { search.step(way) } label: {
            Image(systemName: icon)
                .font(.system(size: 17, weight: .medium))
                .foregroundStyle(search.total > 0 ? .ink : .ink4)
                .frame(width: 34, height: 44)
                .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .disabled(search.total == 0)
        .accessibilityLabel(title)
    }
}
