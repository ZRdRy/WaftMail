import SwiftUI

/// The login code that just arrived, at the top of the screen: the Dynamic Island seems to open.
struct IslandLayer: View {
    var body: some View { CodeLayer().knowsItsBars() }
}

private struct CodeLayer: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.barEdge) private var barEdge
    @Environment(\.horizontalSizeClass) private var widthClass
    /// 0 is the island at rest, 1 wide open.
    @State private var openness: CGFloat = 0
    /// How far a finger pulls it down, or pushes it up.
    @GestureState(resetTransaction: Transaction(animation: Motion.thrown)) private var pull: CGFloat = 0

    var body: some View {
        let codes = SignInCodes.shared
        let isShown = codes.isOpen && !AppLock.shared.isCovered
        GeometryReader { screen in
            if let arrival = codes.arrival, !AppLock.shared.isCovered {
                let floor = Fold.floor(screen.size.width, fold: screen.fold)
                let place = IslandPlace(
                    safeTop: screen.safeAreaInsets.top, width: floor.upperBound - floor.lowerBound,
                    isSlender: Display.isSlender(), hasBar: barEdge == nil || widthClass == .regular
                )
                IslandCapsule(openness: openness + min(pull, 0) / 130, stretch: max(pull, 0), place: place, fades: reduceMotion) {
                    CodeRow(arrival: arrival, topPadding: place.hasIsland ? 36 : 18)
                }
                .background { if isShown { Color.clear.overlayTouches() } }
                .onTapGesture { codes.open() }
                .highPriorityGesture(swipe)
                .accessibilityElement(children: .contain)
                .accessibilityAction(.escape) { codes.close() }
                .statusBarHidden(isShown && place.hasIsland)
                .offset(y: place.top - screen.safeAreaInsets.top)
                .frame(width: floor.upperBound - floor.lowerBound)
                .offset(x: floor.lowerBound)
            }
        }
        .onChange(of: isShown) {
            if isShown {
                withAnimation(motion(.spring(response: 0.46, dampingFraction: 0.78))) { openness = 1 }
            } else {
                withAnimation(motion(.spring(response: 0.36, dampingFraction: 0.9))) { openness = 0 } completion: { codes.didClose() }
            }
        }
    }

    private func motion(_ spring: Animation) -> Animation { reduceMotion ? .easeOut(duration: 0.2) : spring }

    private var swipe: some Gesture {
        DragGesture(minimumDistance: 8, coordinateSpace: .global)
            .updating($pull) { drag, pull, _ in pull = drag.translation.height }
            .onChanged { _ in SignInCodes.shared.touched(true) }
            .onEnded { drag in
                if drag.predictedEndTranslation.height < -40 { SignInCodes.shared.close() } else { SignInCodes.shared.touched(false) }
            }
    }
}

/// Where the capsule sits on this display.
struct IslandPlace: Equatable {
    /// The size of the Dynamic Island, the same on every phone that has one.
    static let rest = CGSize(width: 126, height: 37)

    var hasIsland: Bool
    var top: CGFloat
    var openWidth: CGFloat

    /// Only a phone with a Dynamic Island keeps this much of its top free. On an iPad and an
    /// iPhone Duo it is a card of the size it has on a phone, below the bar when there is one.
    init(safeTop: CGFloat, width: CGFloat, isSlender: Bool, hasBar: Bool = true) {
        hasIsland = isSlender && safeTop >= 59
        top = hasIsland ? safeTop - 48 : isSlender ? safeTop + 2 : hasBar ? max(safeTop + 56, 76) : safeTop + 10
        openWidth = isSlender ? width - 22 : min(400, width - 22)
    }
}

/// Black like the island, growing from its size to that of what it holds. On a phone without an
/// island it comes down from the edge.
private struct IslandCapsule<Content: View>: View, Animatable {
    var openness: CGFloat
    var stretch: CGFloat
    var place: IslandPlace
    var fades: Bool
    @ViewBuilder var content: Content
    @State private var openHeight: CGFloat = 104
    @Environment(\.colorScheme) private var colorScheme

    var animatableData: AnimatablePair<CGFloat, CGFloat> {
        get { AnimatablePair(openness, stretch) }
        set { (openness, stretch) = (newValue.first, newValue.second) }
    }

    var body: some View {
        let grows = place.hasIsland && !fades
        let size = max(0, grows ? openness : 1)
        let seen = min(max((size - 0.45) / 0.55, 0), 1)
        let shape = RoundedRectangle(cornerRadius: mix(18.5, 42, size), style: .continuous)
        content
            .frame(width: place.openWidth)
            .fixedSize(horizontal: false, vertical: true)
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { openHeight = $0 }
            .scaleEffect(0.7 + 0.3 * seen)
            .blur(radius: (1 - seen) * 8)
            .opacity(seen)
            .frame(
                width: mix(IslandPlace.rest.width, place.openWidth, size),
                height: mix(IslandPlace.rest.height, openHeight, size) + 26 * (1 - exp(-stretch / 90))
            )
            .background(.black)
            .clipShape(shape)
            // Black on a dark page would have no edge.
            .overlay { shape.strokeBorder(.white.opacity(colorScheme == .dark ? 0.16 * seen : 0)) }
            .contentShape(shape)
            .background {
                shape.inset(by: 12).fill(.black.opacity(0.5)).blur(radius: 22).offset(y: 18).opacity(min(1, openness * 4))
            }
            .offset(y: grows || fades ? 0 : (openness - 1) * (openHeight + place.top + 30))
            .opacity(fades ? openness : 1)
    }

    private func mix(_ rest: CGFloat, _ open: CGFloat, _ part: CGFloat) -> CGFloat { rest + (open - rest) * part }
}

/// Who sent it, the code, and the button.
private struct CodeRow: View {
    var arrival: SignInCodes.Arrival
    var topPadding: CGFloat

    var body: some View {
        let codes = SignInCodes.shared
        HStack(spacing: 12) {
            Avatar(name: arrival.notch.sender, email: sender?.email ?? "", size: 42)
            VStack(alignment: .leading, spacing: 0) {
                Text(arrival.notch.opensLink ? "\(arrival.notch.sender) · 登录链接" : "\(arrival.notch.sender) · 登录验证码")
                    .font(13).foregroundStyle(.white.opacity(0.62))
                Text(verbatim: arrival.notch.value)
                    .font(arrival.notch.opensLink ? 19 : 25, .semibold, design: .rounded)
                    .monospacedDigit()
                    .tracking(arrival.notch.opensLink ? 0 : 1.4)
                    .foregroundStyle(.white)
                    .speechSpellsOutCharacters(!arrival.notch.opensLink)
            }
            .lineLimit(1)
            .minimumScaleFactor(0.65)
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isButton)
            .accessibilityHint("打开这封邮件")
            .accessibilityAction { codes.open() }
            Button { codes.use() } label: { button(isDone: codes.isCopied) }
                .buttonStyle(.pressable)
        }
        .padding(.leading, 18)
        .padding(.trailing, 14)
        .padding(.top, topPadding)
        .padding(.bottom, 18)
    }

    private var sender: Participant? {
        arrival.letter?.participants.first { $0.displayName == arrival.notch.sender } ?? arrival.letter?.participants.first
    }

    private func button(isDone: Bool) -> some View {
        HStack(spacing: 6) {
            Image(systemName: isDone ? "checkmark" : arrival.notch.opensLink ? "arrow.up.right" : "doc.on.doc")
                .contentTransition(.symbolEffect(.replace, options: .speed(2)))
            Text(isDone ? "已复制" : arrival.notch.opensLink ? "打开链接" : "复制")
        }
        .font(15.5, .semibold)
        .foregroundStyle(.white)
        .padding(.horizontal, 16)
        .frame(minHeight: 42)
        .background(Color(hex: isDone ? 0x1fa05a : 0x2f74f0), in: .capsule)
        .fixedSize()
        .contentShape(.rect.inset(by: -6))
    }
}
