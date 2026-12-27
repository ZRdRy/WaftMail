import SwiftUI

extension ContainerValues {
    /// Where the line above a cell starts.
    @Entry var cellInset: CGFloat = 16
}

/// Rows on one card, with a heading above and a word of explanation below: the mailboxes page,
/// settings and most sheets are made of these.
struct CellGroup<Content: View, Accessory: View>: View {
    var header: Text?
    var footer: Text?
    var content: Content
    var accessory: Accessory
    @Environment(\.isOnSheet) private var isOnSheet

    init(_ header: Text? = nil, footer: Text? = nil, @ViewBuilder content: () -> Content, @ViewBuilder accessory: () -> Accessory) {
        self.header = header
        self.footer = footer
        self.content = content()
        self.accessory = accessory()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let header {
                HStack(spacing: 6) {
                    header.font(13, .semibold).foregroundStyle(.ink2).accessibilityAddTraits(.isHeader)
                    Spacer(minLength: 0)
                    accessory
                }
                .padding(.horizontal, 16)
                .padding(.bottom, 7)
            }
            VStack(spacing: 0) {
                Group(subviews: content) { cells in
                    ForEach(cells) { cell in
                        if cell.id != cells.first?.id {
                            Color.hairline.frame(height: 0.5).padding(.leading, cell.containerValues.cellInset).padding(.trailing, 16)
                        }
                        cell
                    }
                }
            }
            .background(isOnSheet ? .sheetCard : .card)
            .clipShape(.rect(cornerRadius: 24, style: .continuous))
            if let footer {
                footer.font(13).lineSpacing(2.5).foregroundStyle(.ink3).padding(.horizontal, 16).padding(.top, 8)
            }
        }
        .padding(.horizontal, 16)
        .padding(.bottom, 22)
    }
}

extension CellGroup where Accessory == EmptyView {
    init(_ header: Text? = nil, footer: Text? = nil, @ViewBuilder content: () -> Content) {
        self.init(header, footer: footer, content: content) { EmptyView() }
    }
}

/// One row of a `CellGroup`: an icon, a title with an optional second line, and what is at its end.
struct Cell<Icon: View, Trailing: View>: View {
    var title: Text
    var detail: Text?
    var icon: Icon
    var trailing: Trailing

    init(_ title: Text, detail: Text? = nil, @ViewBuilder icon: () -> Icon, @ViewBuilder trailing: () -> Trailing) {
        self.title = title
        self.detail = detail
        self.icon = icon()
        self.trailing = trailing()
    }

    var body: some View {
        HStack(spacing: 12) {
            icon
            VStack(alignment: .leading, spacing: 2) {
                title.font(17)
                if let detail { detail.font(13).lineSpacing(2).foregroundStyle(.ink3) }
            }
            .multilineTextAlignment(.leading)
            Spacer(minLength: 0)
            trailing
        }
        .padding(.horizontal, 16)
        .padding(.vertical, detail == nil ? 9 : 10)
        .frame(minHeight: 52)
        .contentShape(.rect)
        .containerValue(\.cellInset, Icon.self == EmptyView.self ? 16 : 58)
    }
}

extension Cell where Icon == EmptyView {
    init(_ title: Text, detail: Text? = nil, @ViewBuilder trailing: () -> Trailing) {
        self.init(title, detail: detail, icon: { EmptyView() }, trailing: trailing)
    }
}

extension Cell where Trailing == EmptyView {
    /// Disfavored, so that a single trailing closure means the end of the cell.
    @_disfavoredOverload
    init(_ title: Text, detail: Text? = nil, @ViewBuilder icon: () -> Icon) {
        self.init(title, detail: detail, icon: icon) { EmptyView() }
    }
}

extension Cell where Icon == EmptyView, Trailing == EmptyView {
    init(_ title: Text, detail: Text? = nil) {
        self.init(title, detail: detail, icon: { EmptyView() }) { EmptyView() }
    }
}

/// The value and the arrow at the end of a cell that leads somewhere.
struct CellValue: View {
    enum Mark { case none, forward, choice, tick }

    var text: Text?
    var mark: Mark

    init(_ text: Text? = nil, mark: Mark = .forward) {
        self.text = text
        self.mark = mark
    }

    var body: some View {
        HStack(spacing: 6) {
            text?.font(16).foregroundStyle(.ink3).lineLimit(1).monospacedDigit()
            switch mark {
            case .none: EmptyView()
            case .forward: Image(systemName: "chevron.right").font(.system(size: 14, weight: .semibold)).foregroundStyle(.ink4)
            case .choice: Image(systemName: "chevron.up.chevron.down").font(.system(size: 13, weight: .medium)).foregroundStyle(.ink4)
            case .tick: Image(systemName: "checkmark").font(.system(size: 17, weight: .semibold)).foregroundStyle(.brand)
            }
        }
    }
}

/// A white symbol on a small coloured tile, as in the system's settings.
struct TileIcon: View {
    var icon: String
    var color: Color

    init(_ icon: String, _ color: Color) {
        self.icon = icon
        self.color = color
    }

    var body: some View {
        Image(systemName: icon)
            .font(.system(size: 15, weight: .medium))
            .foregroundStyle(.white)
            .frame(width: 30, height: 30)
            .background(color, in: .rect(cornerRadius: 9, style: .continuous))
            .accessibilityHidden(true)
    }
}

/// A plain symbol at the front of a cell.
struct CellIcon: View {
    var icon: String
    var color: Color

    init(_ icon: String, _ color: Color = .brand) {
        self.icon = icon
        self.color = color
    }

    var body: some View {
        Image(systemName: icon).font(.system(size: 19)).foregroundStyle(color).frame(width: 30).accessibilityHidden(true)
    }
}

/// A cell that is a button: its background darkens under the finger, and a little under a pointer.
struct CellButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View { Face(configuration: configuration) }

    private struct Face: View {
        let configuration: Configuration
        @State private var isPointedAt = false

        var body: some View {
            configuration.label
                .background(configuration.isPressed ? Color.wash2 : isPointedAt ? .wash : .clear)
                .animation(configuration.isPressed ? nil : .easeOut(duration: 0.3), value: configuration.isPressed)
                .onHover { isPointedAt = $0 }
        }
    }
}

extension ButtonStyle where Self == CellButtonStyle {
    static var cell: CellButtonStyle { CellButtonStyle() }
}

extension View {
    /// What this row leads to is open beside it.
    func marked(_ isOpen: Bool) -> some View {
        background(Color.brand.opacity(isOpen ? 0.1 : 0)).accessibilityAddTraits(isOpen ? .isSelected : [])
    }
}

/// A switch in a cell.
struct ToggleCell: View {
    var title: Text
    var detail: Text?
    @Binding var isOn: Bool

    init(_ title: Text, detail: Text? = nil, isOn: Binding<Bool>) {
        self.title = title
        self.detail = detail
        _isOn = isOn
    }

    var body: some View {
        Toggle(isOn: $isOn) {
            VStack(alignment: .leading, spacing: 2) {
                title.font(17)
                if let detail { detail.font(13).lineSpacing(2).foregroundStyle(.ink3) }
            }
        }
        .tint(.toggleOn)
        .padding(.horizontal, 16)
        .padding(.vertical, detail == nil ? 9 : 10)
        .frame(minHeight: 52)
        .sensoryFeedback(.selection, trigger: isOn)
    }
}
