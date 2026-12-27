import SwiftUI

/// What stands in the keyboard's place while a tool is open. Changing from one panel to another
/// slides in the direction of their buttons.
struct ComposePanels: View {
    var model: ComposeModel
    /// Panels stay as they were left, from the first time they are opened.
    @State private var seen: Set<Keyboard.Panel> = []
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let open = model.keyboard.panel
        GeometryReader { space in
            ZStack {
                ForEach(Keyboard.Panel.allCases, id: \.self) { panel in
                    if panel == open || seen.contains(panel) {
                        let isOpen = panel == open
                        PanelContent(model: model, panel: panel)
                            .offset(x: reduceMotion || isOpen ? 0 : panel.rawValue < (open ?? panel).rawValue ? -24 : 24)
                            .opacity(isOpen ? 1 : 0)
                            .allowsHitTesting(isOpen)
                            .accessibilityHidden(!isOpen)
                    }
                }
            }
            .environment(\.panelSpread, PanelSpread(width: space.size.width, fold: space.fold?.moved(x: -12, y: 0)))
            .padding(EdgeInsets(top: 12, leading: 12, bottom: space.safeAreaInsets.bottom > 0 ? 2 : 12, trailing: 12))
        }
        .background { UnevenRoundedRectangle(topLeadingRadius: 28, topTrailingRadius: 28, style: .continuous).fill(Self.ground).ignoresSafeArea() }
        .foregroundStyle(.ink)
        .tint(.brand)
        .onChange(of: open, initial: true) { if let open { seen.insert(open) } }
    }

    static let ground = Color(light: Color(hex: 0xeaedf3), dark: Color(hex: 0x202229))
}

private struct PanelContent: View {
    var model: ComposeModel
    var panel: Keyboard.Panel

    var body: some View {
        switch panel {
        case .format: FormatPanel(editor: model.editor)
        case .attachments: AttachmentPanel(model: model)
        case .ai: WritingPanel(model: model)
        case .insert: InsertPanel(model: model)
        }
    }
}

/// A panel beside its button, as large as on a phone.
struct FloatingPanel: View {
    var model: ComposeModel
    var panel: Keyboard.Panel

    var body: some View {
        PanelContent(model: model, panel: panel)
            .padding(14)
            .frame(width: 400, height: panel == .attachments ? 360 : 296)
            .foregroundStyle(.ink)
            .tint(.brand)
            .presentationBackground(ComposePanels.ground)
            .presentationCompactAdaptation(.popover)
    }
}

/// How a panel lies on a display that is wider than a phone's: one half of it beside the other. If
/// the display is folded like a book, they keep clear of the fold.
struct PanelSpread: Equatable {
    var isWide = false
    var gap: ClosedRange<CGFloat>?

    init() {}

    init(width: CGFloat, fold: Fold?) {
        isWide = width > 700
        if isWide, let fold, fold.isBent, fold.isUpright { gap = fold.frame.minX...fold.frame.maxX }
    }
}

extension EnvironmentValues {
    @Entry var panelSpread = PanelSpread()
}

/// Cells in columns over the whole panel. A fold has as many of them on its left as on its right.
struct PanelGrid<Cells: View>: View {
    var columns: Int
    var rows: [PanelRow]
    @ViewBuilder var cells: Cells
    @Environment(\.panelSpread) private var spread

    var body: some View { PanelCells(columns: columns, rows: rows, gap: spread.gap) { cells } }
}

enum PanelRow { case fixed(CGFloat), share(CGFloat, least: CGFloat = 0) }

/// Cells in columns, with rows that share the height of the keyboard.
struct PanelCells: Layout {
    var columns: Int
    var rows: [PanelRow]
    var gap: ClosedRange<CGFloat>?
    var spacing: CGFloat = 8

    struct Span: LayoutValueKey { static let defaultValue = 1 }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize { proposal.replacingUnspecifiedDimensions() }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let heights = heights(in: bounds.height), columnsAcross = across(bounds.width)
        var row = 0, column = 0, y = bounds.minY
        for view in subviews {
            let span = min(view[Span.self], columns)
            if column + span > columns {
                y += (heights.indices.contains(row) ? heights[row] : 0) + spacing
                (row, column) = (row + 1, 0)
            }
            let start = columnsAcross[column].lowerBound, end = columnsAcross[column + span - 1].upperBound
            let size = CGSize(width: end - start, height: heights.indices.contains(row) ? heights[row] : 0)
            view.place(at: CGPoint(x: bounds.minX + start, y: y), proposal: ProposedViewSize(size))
            column += span
        }
    }

    /// Where the columns begin and end.
    private func across(_ width: CGFloat) -> [ClosedRange<CGFloat>] {
        func columns(_ count: Int, from start: CGFloat, to end: CGFloat) -> [ClosedRange<CGFloat>] {
            let width = max(0, end - start - spacing * CGFloat(count - 1)) / CGFloat(count)
            return (0..<count).map { start + CGFloat($0) * (width + spacing)...start + CGFloat($0) * (width + spacing) + width }
        }
        guard let gap, self.columns.isMultiple(of: 2), gap.lowerBound > 0, gap.upperBound < width else { return columns(self.columns, from: 0, to: width) }
        return columns(self.columns / 2, from: 0, to: gap.lowerBound) + columns(self.columns / 2, from: gap.upperBound, to: width)
    }

    private func heights(in height: CGFloat) -> [CGFloat] {
        var left = height - spacing * CGFloat(rows.count - 1), shares: CGFloat = 0
        for row in rows {
            switch row {
            case .fixed(let height): left -= height
            case .share(let share, _): shares += share
            }
        }
        let unit = max(0, left) / max(shares, 0.01)
        return rows.map { row in
            switch row {
            case .fixed(let height): height
            case .share(let share, let least): max(least, share * unit)
            }
        }
    }
}

extension View {
    /// How many columns of a `PanelGrid` a cell takes.
    func columns(_ count: Int) -> some View { layoutValue(key: PanelCells.Span.self, value: count) }
}

/// The ground of a cell: it darkens and gives a little under the finger.
struct PanelCellStyle: ButtonStyle {
    var cornerRadius: CGFloat = 16

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(configuration.isPressed ? Self.pressed : Self.ground, in: .rect(cornerRadius: cornerRadius, style: .continuous))
            .contentShape(.rect(cornerRadius: cornerRadius, style: .continuous))
            .scaleEffect(configuration.isPressed ? 0.955 : 1)
            .animation(configuration.isPressed ? .easeOut(duration: 0.08) : Motion.standard, value: configuration.isPressed)
    }

    static let ground = Color(light: .white, dark: Color(hex: 0xffffff, opacity: 0.085))
    private static let pressed = Color(light: Color(hex: 0xdfe4ed), dark: Color(hex: 0xffffff, opacity: 0.17))
}

/// A sign with its name below it.
struct PanelCell: View {
    var name: LocalizedStringResource
    var sign: Polish.Sign
    /// What it does is on at the caret.
    var isOn = false
    var tint = Color.ink
    var action: () -> Void

    var body: some View {
        Button(action: action) {
            VStack(spacing: 5) {
                Group {
                    switch sign {
                    case .icon(let icon): Image(systemName: icon).font(.system(size: 20))
                    case .letters(let letters): Text(verbatim: letters).font(.system(size: 18, weight: .semibold, design: .rounded))
                    }
                }
                .foregroundStyle(isOn ? .brand : tint)
                .frame(height: 24)
                Text(name).font(13.5).lineLimit(1).minimumScaleFactor(0.7)
            }
            .foregroundStyle(isOn ? .brand : .ink)
            .padding(.horizontal, 4)
        }
        .buttonStyle(PanelCellStyle())
        .accessibilityLabel(Text(name))
        .accessibilityAddTraits(isOn ? .isSelected : [])
    }
}

/// A sign with a name and a line of detail beside it.
struct PanelWideCell: View {
    var name: Text
    var detail: Text
    var icon: String
    var isOn = false
    var action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 11) {
                Image(systemName: icon).font(.system(size: 20)).foregroundStyle(isOn ? .brand : .ink).frame(width: 24)
                    .environment(\.locale, .plainSymbols)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 1) {
                    name.font(15.5)
                    detail.font(13).foregroundStyle(.ink3)
                }
                .lineLimit(1)
                .minimumScaleFactor(0.75)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 15)
        }
        .buttonStyle(PanelCellStyle())
        .accessibilityAddTraits(isOn ? .isSelected : [])
    }
}
