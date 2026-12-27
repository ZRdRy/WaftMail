import SwiftUI

extension EnvironmentValues {
    /// Cards are a little lighter on a sheet than on a page.
    @Entry var isOnSheet = false
}

/// The top of a sheet: close on the left, the title, and at most one more button.
struct SheetHeader<Trailing: View>: View {
    var title: Text
    var closeIcon = "xmark"
    var onClose: (() -> Void)?
    var trailing: Trailing
    @Environment(\.dismiss) private var dismiss
    /// How much further in the buttons stand, out of the way of what the system shows there.
    @State private var inset = EdgeInsets()

    init(_ title: Text, closeIcon: String = "xmark", onClose: (() -> Void)? = nil, @ViewBuilder trailing: () -> Trailing) {
        self.title = title
        self.closeIcon = closeIcon
        self.onClose = onClose
        self.trailing = trailing()
    }

    var body: some View {
        HStack(spacing: 8) {
            GlassIconButton(closeIcon == "xmark" ? "关闭" : "返回", icon: closeIcon) { onClose?() ?? dismiss() }
            // In the middle of the sheet for as long as there is room, not only of what is left between the buttons.
            ViewThatFits(in: .horizontal) {
                name.padding(.leading, max(0, inset.trailing - inset.leading)).padding(.trailing, max(0, inset.leading - inset.trailing))
                name
            }
            .frame(maxWidth: .infinity)
            Color.clear.frame(width: 44, height: 44).overlay { trailing }
        }
        .padding(.leading, 16 + inset.leading)
        .padding(.trailing, 16 + inset.trailing)
        .padding(.top, 16)
        .padding(.bottom, 12)
        .onGeometryChange(for: EdgeInsets.self) { header in
            let taken = header.taken, hasButton = Trailing.self != EmptyView.self
            return EdgeInsets(top: 0, leading: max(0, taken.leading - 16), bottom: 0, trailing: hasButton ? max(0, taken.trailing - 16) : 0)
        } action: { inset = $0 }
        .animation(.smooth(duration: 0.25), value: inset)
    }

    private var name: some View { title.font(17, .semibold).lineLimit(1).accessibilityAddTraits(.isHeader) }
}

extension SheetHeader where Trailing == EmptyView {
    init(_ title: Text, closeIcon: String = "xmark", onClose: (() -> Void)? = nil) {
        self.init(title, closeIcon: closeIcon, onClose: onClose) { EmptyView() }
    }
}

/// The buttons that stay at the bottom of a sheet.
struct SheetFooter<Content: View>: View {
    @ViewBuilder var content: Content

    var body: some View {
        VStack(spacing: 8) { content }.padding(.horizontal, 16).padding(.top, 10).padding(.bottom, 12)
    }
}

extension View {
    /// The look every sheet shares. Put it on the content of the sheet.
    func sheetStyle() -> some View { pageSheetStyle().environment(\.isOnSheet, true).presentationBackground(Color.sheet) }

    /// For a sheet with pages, which look as they do anywhere else.
    func pageSheetStyle() -> some View {
        frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .modifier(SheetSides())
            .foregroundStyle(.ink)
            .presentationDragIndicator(.visible)
    }

    /// A sheet as tall as its content. What has no room on the screen, beside the keyboard of a
    /// phone held sideways for example, scrolls.
    func fittedSheet() -> some View { modifier(FittedSheet()) }
}

/// On the outer display of an iPhone Duo bars stand at the side, and all content keeps out of that
/// strip. The few buttons of a sheet are at its top, so its content gets the whole width. Held
/// sideways that would cost height, which is scarce there: then the other side is left free as well.
private struct SheetSides: ViewModifier {
    @Environment(\.verticalSizeClass) private var height
    @State private var sides = EdgeInsets()

    func body(content: Content) -> some View {
        let even = content
            .padding(.leading, max(0, sides.trailing - sides.leading))
            .padding(.trailing, max(0, sides.leading - sides.trailing))
            .onGeometryChange(for: EdgeInsets.self) { $0.safeAreaInsets } action: { sides = $0 }
        if #available(iOS 27.1, *) {
            even.toolbarVerticalBehavior(height == .compact ? .automatic : .disabled)
        } else {
            even
        }
    }
}

private struct FittedSheet: ViewModifier {
    @State private var height: CGFloat = 300

    func body(content: Content) -> some View {
        ScrollView {
            content
                .frame(maxWidth: .infinity)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
        }
        .scrollBounceBehavior(.basedOnSize)
        .sheetStyle()
        .presentationDetents([.height(height)])
    }
}
