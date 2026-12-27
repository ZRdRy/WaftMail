import Observation
import SwiftUI

/// The words of a conversation's latest message, for its card.
@Observable final class PeekWords {
    private(set) var text: String

    init(of row: RowModel, core: CoreClient) {
        text = row.thread.snippet.orBlankDraft
        Task {
            guard let latest = try? await core.thread(row.thread.id, spam: row.role == .spam)?.messages.last,
                  let body = try? await core.body(of: latest.id, version: latest.bodyVersion ?? 0)
            else { return }
            let words = Self.tidy(body.textBody)
            if !words.isEmpty { text = words }
        }
    }

    /// As much as the card can show: with its paragraphs, but without the gaps a layout leaves behind.
    static func tidy(_ text: String) -> String {
        var lines: [String] = []
        for line in text.prefix(2000).split(separator: "\n", omittingEmptySubsequences: false) {
            let words = line.trimmingCharacters(in: .whitespacesAndNewlines)
            if !words.isEmpty || lines.last?.isEmpty == false { lines.append(words) }
        }
        return String(lines.joined(separator: "\n").prefix(700)).trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

/// The card that rises from a row pressed long: how the latest message begins.
struct MailPeek: View {
    let row: RowModel
    let words: PeekWords
    let width: CGFloat
    @State private var height: CGFloat = 0

    private static let lowest: CGFloat = 96
    private static let highest: CGFloat = 268

    var body: some View {
        card
            .frame(width: width)
            .fixedSize(horizontal: false, vertical: true)
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
            .frame(minHeight: Self.lowest, maxHeight: Self.highest, alignment: .top)
            .clipped()
            .overlay(alignment: .bottom) {
                if height > Self.highest {
                    LinearGradient(colors: [.raised.opacity(0), .raised], startPoint: .top, endPoint: .bottom).frame(height: 54)
                }
            }
            .background(.raised)
            .accessibilityElement(children: .combine)
    }

    private var card: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 10) {
                Avatar(name: row.person.displayName, email: row.person.email, size: 32)
                VStack(alignment: .leading, spacing: 0) {
                    Text(verbatim: row.who).font(15, .bold).foregroundStyle(.ink)
                    Text(DateText.full(row.thread.date)).font(13).foregroundStyle(.ink3)
                }
                .lineLimit(1)
            }
            Text(verbatim: row.thread.title)
                .font(19, .bold)
                .foregroundStyle(.ink)
                .lineLimit(2)
                .padding(.top, 12)
                .padding(.bottom, 6)
            Text(verbatim: words.text).font(15.5).foregroundStyle(.ink2).lineSpacing(3)
        }
        .frame(maxWidth: .infinity, alignment: .topLeading)
        .padding(.horizontal, 20)
        .padding(.vertical, 18)
    }
}
