import SwiftUI

/// A small label under a row: an attachment, a tag, a time.
struct Chip: View {
    enum Kind {
        /// Outlined: a file, a count.
        case plain
        /// Filled softly with its colour: a label, a warning.
        case tinted(Color)
    }

    var text: Text
    var icon: String?
    var kind: Kind
    /// It is a button with more behind it.
    var opens = false

    init(_ text: Text, icon: String? = nil, _ kind: Kind = .plain, opens: Bool = false) {
        self.text = text
        self.icon = icon
        self.kind = kind
        self.opens = opens
    }

    var body: some View {
        switch kind {
        case .plain:
            label(size: 13)
                .foregroundStyle(.ink2)
                .padding(.horizontal, 10)
                .frame(height: 27)
                .overlay { RoundedRectangle(cornerRadius: 9, style: .continuous).strokeBorder(Color.hairline, lineWidth: 0.75) }
                .frame(maxWidth: 210, alignment: .leading)
                .fixedSize()
        case .tinted(let color):
            label(size: 12)
                .fontWeight(.medium)
                .foregroundStyle(Color(light: color, dark: color.mix(with: .white, by: 0.3)))
                .padding(.horizontal, 8)
                .frame(height: 22)
                .background(color.opacity(0.13), in: .rect(cornerRadius: 7, style: .continuous))
        }
    }

    private func label(size: CGFloat) -> some View {
        HStack(spacing: 5) {
            if let icon { Image(systemName: icon).font(.system(size: size)) }
            text.font(size).lineLimit(1)
            if opens { Image(systemName: "chevron.down").font(.system(size: size - 3, weight: .bold)).opacity(0.7) }
        }
    }
}

/// A login code with a button that copies it.
struct CodeChip: View {
    var code: String
    var onCopy: () -> Void
    @State private var isCopied = false

    var body: some View {
        HStack(spacing: 9) {
            Text(Self.grouped(code)).font(14.5, .semibold).monospacedDigit().kerning(0.8)
            Button {
                Clipboard.put(code)
                Haptic.success()
                isCopied = true
                onCopy()
            } label: {
                Text(isCopied ? "已复制" : "复制")
                    .font(12.5, .semibold)
                    .foregroundStyle(.white)
                    .padding(.horizontal, 9)
                    .frame(height: 23)
                    .background(.brand, in: .rect(cornerRadius: 7, style: .continuous))
                    .contentShape(.rect.inset(by: -10))
            }
            .buttonStyle(.pressable)
        }
        .foregroundStyle(.brandText)
        .padding(.leading, 10)
        .padding(.trailing, 4)
        .frame(height: 30)
        .background(.brandSoft, in: .rect(cornerRadius: 9, style: .continuous))
    }

    /// Six digits read more easily as two groups of three.
    static func grouped(_ code: String) -> String {
        guard code.count == 6 || code.count == 8, code.allSatisfy(\.isNumber) else { return code }
        let half = code.index(code.startIndex, offsetBy: code.count / 2)
        return "\(code[..<half]) \(code[half...])"
    }
}

/// A line of advice above a list: no network, a mailbox that needs its password.
struct Notice: View {
    var icon: String
    var text: Text
    var isWarning = false
    var action: (title: LocalizedStringKey, run: () -> Void)?

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: icon).font(.system(size: 16, weight: .medium)).foregroundStyle(isWarning ? .amber : .ink2)
            text.font(14).frame(maxWidth: .infinity, alignment: .leading)
            if let action {
                Button(action.title, action: action.run).font(14, .semibold).foregroundStyle(.brandText)
            }
        }
        .foregroundStyle(isWarning ? .ink : .ink2)
        .padding(.horizontal, 14)
        .padding(.vertical, 11)
        .background(isWarning ? Color.amberSoft : .wash, in: .rect(cornerRadius: 18, style: .continuous))
        .padding(.horizontal, 16)
    }
}

/// The small title in the bar, which appears once the large one has scrolled away.
struct BarTitle: View {
    var title: Text
    var detail: Text?
    var isShown = true

    init(_ title: Text, detail: Text? = nil, isShown: Bool = true) {
        self.title = title
        self.detail = detail
        self.isShown = isShown
    }

    var body: some View {
        VStack(spacing: 0) {
            title.font(17, .semibold)
            detail?.font(12).foregroundStyle(.ink2)
        }
        .lineLimit(1)
        .foregroundStyle(.ink)
        .opacity(isShown ? 1 : 0)
        .animation(.easeOut(duration: 0.18), value: isShown)
        .accessibilityHidden(!isShown)
    }
}

/// How the bars at the bottom of the pages stand: all at one height, so that nothing moves from
/// one page to the next.
extension View {
    /// Sets a bar a little into the space of the home indicator, as the bars of the system are,
    /// and clear of the edge on a phone without one. While it is raised it stands on the keyboard.
    func atBottomEdge(isRaised: Bool = false) -> some View { modifier(BottomEdge(isRaised: isRaised)) }
}

private struct BottomEdge: ViewModifier {
    var isRaised: Bool
    @State private var indicator: CGFloat = 34

    func body(content: Content) -> some View {
        content
            .padding(.bottom, isRaised ? 10 : indicator > 0 ? -6 : 16)
            .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.bottom } action: { indicator = $0 }
    }
}

extension View {
    /// Centres a text and breaks it into lines of about the same length, so that no single word is
    /// left over on the last one.
    func balanced() -> some View { Balanced { multilineTextAlignment(.center) } }
}

private struct Balanced: Layout {
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let text = subviews.first else { return .zero }
        guard let width = proposal.width, width.isFinite, width > 60 else { return text.sizeThatFits(proposal) }
        let ideal = text.sizeThatFits(.unspecified)
        if ideal.width <= width { return ideal }
        let whole = text.sizeThatFits(ProposedViewSize(width: width, height: nil))
        var (tooNarrow, fits) = (width / 2, width)
        while fits - tooNarrow > 3 {
            let middle = (tooNarrow + fits) / 2
            let isEnough = text.sizeThatFits(ProposedViewSize(width: middle, height: nil)).height <= whole.height
            if isEnough { fits = middle } else { tooNarrow = middle }
        }
        return CGSize(width: fits, height: whole.height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: CGPoint(x: bounds.midX, y: bounds.minY), anchor: .top, proposal: ProposedViewSize(bounds.size))
    }
}

/// Puts views in rows, starting a new row when one is full.
struct Flow: Layout {
    var spacing: CGFloat = 6

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let rows = rows(width: proposal.width ?? .infinity, subviews)
        return CGSize(
            width: proposal.width ?? rows.map(\.width).max() ?? 0,
            height: rows.reduce(0) { $0 + $1.height } + spacing * CGFloat(max(0, rows.count - 1))
        )
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var y = bounds.minY
        for row in rows(width: bounds.width, subviews) {
            var x = bounds.minX
            for index in row.indices {
                let size = subviews[index].sizeThatFits(ProposedViewSize(width: bounds.width, height: nil))
                subviews[index].place(at: CGPoint(x: x, y: y + (row.height - size.height) / 2), proposal: ProposedViewSize(size))
                x += size.width + spacing
            }
            y += row.height + spacing
        }
    }

    private struct Row { var indices: [Int] = []; var width: CGFloat = 0; var height: CGFloat = 0 }

    private func rows(width: CGFloat, _ subviews: Subviews) -> [Row] {
        var rows = [Row()]
        for index in subviews.indices {
            let size = subviews[index].sizeThatFits(ProposedViewSize(width: width, height: nil))
            let last = rows[rows.count - 1]
            if !last.indices.isEmpty, last.width + spacing + size.width > width { rows.append(Row()) }
            let gap = rows[rows.count - 1].indices.isEmpty ? 0 : spacing
            rows[rows.count - 1].indices.append(index)
            rows[rows.count - 1].width += gap + size.width
            rows[rows.count - 1].height = max(rows[rows.count - 1].height, size.height)
        }
        return rows
    }
}
