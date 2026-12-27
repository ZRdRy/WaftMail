import SwiftUI

extension View {
    /// A cell of a card that is drawn row by row. Folders can number in the hundreds, and in a
    /// lazy stack only those on screen are made; together they look like a `CellGroup`.
    func cardRow(isFirst: Bool, isLast: Bool, inset: CGFloat = 58) -> some View {
        modifier(CardRow(isFirst: isFirst, isLast: isLast, inset: inset))
    }
}

private struct CardRow: ViewModifier {
    var isFirst: Bool
    var isLast: Bool
    var inset: CGFloat
    @Environment(\.isOnSheet) private var isOnSheet

    func body(content: Content) -> some View {
        let shape = UnevenRoundedRectangle(
            topLeadingRadius: isFirst ? 24 : 0, bottomLeadingRadius: isLast ? 24 : 0,
            bottomTrailingRadius: isLast ? 24 : 0, topTrailingRadius: isFirst ? 24 : 0, style: .continuous
        )
        content
            .overlay(alignment: .top) {
                if !isFirst { Color.hairline.frame(height: 0.5).padding(.leading, inset).padding(.trailing, 16) }
            }
            .clipShape(shape)
            // Reaches under the next row, so that no seam shows where they meet between two pixels.
            .background { shape.fill(isOnSheet ? .sheetCard : .card).padding(.bottom, isLast ? 0 : -1) }
            .padding(.horizontal, 16)
    }
}

/// The colour of a folder, where other cells have their symbol.
struct FolderDot: View {
    var color: String?

    var body: some View {
        Circle().fill(Color(css: color) ?? .brand).frame(width: 12, height: 12).frame(width: 30).accessibilityHidden(true)
    }
}
