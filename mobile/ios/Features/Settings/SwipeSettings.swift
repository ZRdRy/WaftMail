import SwiftUI

/// What swiping a row in a list does, with a picture of each side.
struct SwipeSettings: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        @Bindable var prefs = app.prefs
        SettingsFrame("滑动操作") {
            CellGroup {
                VStack(spacing: 10) {
                    SwipePicture(edge: .trailing, full: prefs.swipeLeftFull, second: prefs.swipeLeftSecond)
                    SwipePicture(edge: .leading, full: prefs.swipeRightFull, second: prefs.swipeRightSecond)
                }
                .padding(14)
                .animation(Motion.quick, value: [prefs.swipeLeftFull, prefs.swipeLeftSecond, prefs.swipeRightFull, prefs.swipeRightSecond])
            }
            CellGroup(Text("往左滑")) { side(full: $prefs.swipeLeftFull, second: $prefs.swipeLeftSecond) }
            CellGroup(Text("往右滑")) { side(full: $prefs.swipeRightFull, second: $prefs.swipeRightSecond) }
        }
    }

    @ViewBuilder private func side(full: Binding<SwipeAction>, second: Binding<SwipeAction>) -> some View {
        SettingsMenuRow(Text("滑到底"), choices: Self.choices, selection: trading(full, with: second))
        SettingsMenuRow(Text("中间的按钮"), choices: Self.choices, selection: trading(second, with: full))
    }

    private static let choices = SwipeAction.allCases.map { SettingsChoice($0, Text($0.name)) }

    /// Two buttons that do the same are no use: choosing what the other one does swaps them.
    private func trading(_ place: Binding<SwipeAction>, with other: Binding<SwipeAction>) -> Binding<SwipeAction> {
        Binding { place.wrappedValue } set: { action in
            if action == other.wrappedValue { other.wrappedValue = place.wrappedValue }
            place.wrappedValue = action
        }
    }
}

/// A row pushed aside, with the two buttons it uncovers at that edge.
private struct SwipePicture: View {
    var edge: HorizontalEdge
    var full: SwipeAction
    var second: SwipeAction

    var body: some View {
        HStack(spacing: 6) {
            if edge == .leading { tile(full); tile(second) }
            row
            if edge == .trailing { tile(second); tile(full) }
        }
        .frame(height: 56)
        .accessibilityElement()
        .accessibilityLabel(edge == .leading ? Text("往右滑") : Text("往左滑"))
        .accessibilityValue(Text(verbatim: [second, full].map { String(localized: $0.name) }.joined(separator: ", ")))
    }

    private func tile(_ action: SwipeAction) -> some View {
        Image(systemName: action.icon)
            .font(.system(size: 19, weight: .medium))
            .foregroundStyle(.white)
            .contentTransition(.symbolEffect(.replace))
            .frame(width: 56, height: 56)
            .background(action.tint, in: .rect(cornerRadius: 22, style: .continuous))
    }

    private var row: some View {
        HStack(alignment: .top, spacing: 9) {
            Circle().fill(Color(hex: 0x9cc4ff)).frame(width: 27, height: 27)
            GeometryReader { place in
                VStack(alignment: .leading, spacing: 8) {
                    RoundedRectangle(cornerRadius: 3.5).fill(.wash2).frame(height: 7)
                    RoundedRectangle(cornerRadius: 3.5).fill(.wash2).frame(width: place.size.width * 0.62, height: 7)
                }
            }
        }
        .padding(.top, 14)
        .padding(.leading, 12)
        .padding(.trailing, 14)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(.wash, in: .rect(cornerRadius: 18, style: .continuous))
    }
}
