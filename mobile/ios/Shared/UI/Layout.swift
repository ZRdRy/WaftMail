import SwiftUI

/// The display the app is on.
enum Display {
    /// Long and narrow, as of every iPhone that does not fold: there is only ever room for one
    /// page, and that upright.
    static func isSlender(_ screen: UIScreen? = nil) -> Bool {
        guard UIDevice.current.userInterfaceIdiom == .phone, let size = (screen ?? current)?.bounds.size else { return false }
        return min(size.width, size.height) < max(size.width, size.height) * 0.6
    }

    private static var current: UIScreen? { UIApplication.shared.connectedScenes.lazy.compactMap { ($0 as? UIWindowScene)?.screen }.first }
}

extension EnvironmentValues {
    /// The page a view is on.
    @Entry var page: Route?
    /// The side of the page the system puts its bars at, where a display is nearly as wide as it
    /// is high; `nil`: they are at the top and at the bottom.
    @Entry var barEdge: HorizontalEdge?
    /// Which of the sheets and pages of the router this is.
    @Entry var presentedId: UUID?
}

extension View {
    /// Tells the views in a page where its bars are.
    @ViewBuilder func knowsItsBars() -> some View {
        if #available(iOS 27.1, *) { modifier(BarEdge()) } else { self }
    }
}

extension View {
    /// For a row that scrolls sideways. It ends at the bars, where those are at the side, and not
    /// at the edge of the display: there it fades out.
    func fadesAtBars() -> some View { modifier(FadingAtBars()) }
}

private struct FadingAtBars: ViewModifier {
    @Environment(\.barEdge) private var edge

    func body(content: Content) -> some View {
        if let edge {
            content.mask {
                HStack(spacing: 0) {
                    if edge == .leading { fade(from: .trailing) }
                    Color.black
                    if edge == .trailing { fade(from: .leading) }
                }
            }
        } else {
            content
        }
    }

    private func fade(from start: UnitPoint) -> some View {
        LinearGradient(colors: [.black, .clear], startPoint: start, endPoint: start == .leading ? .trailing : .leading).frame(width: 24)
    }
}

@available(iOS 27.1, *)
private struct BarEdge: ViewModifier {
    @Environment(\.toolbarVerticalEdge) private var edge

    func body(content: Content) -> some View { content.environment(\.barEdge, edge) }
}

extension ToolbarContent {
    /// Stays in view when there is no room for all the buttons.
    @ToolbarContentBuilder func staysInView() -> some ToolbarContent {
        if #available(iOS 27.0, *) { visibilityPriority(.high) } else { self }
    }
}

/// "⋯", with everything else that can be done on a page. The system's bar at the side has such a
/// menu already, for the buttons there is no room for; there this becomes a part of that.
struct MoreMenu<Choices: View>: ToolbarContent {
    var edge: HorizontalEdge?
    var isDisabled = false
    @ViewBuilder var choices: Choices

    var body: some ToolbarContent {
        if edge != nil, #available(iOS 27.0, *) {
            ToolbarOverflowMenu { choices.disabled(isDisabled) }
        } else {
            ToolbarItem(placement: .topBarTrailing) {
                Menu { choices } label: { Label("更多", systemImage: "ellipsis") }.menuOrder(.fixed).tint(.ink).disabled(isDisabled)
            }
        }
    }
}
