import SwiftUI

/// The blue of Waft's icon.
///
/// Together with `WelcomeMark` it is the first thing to be seen: iOS shows a still picture of the
/// two (App/LaunchScreen.storyboard) until the app draws them itself. After a change, `LaunchTests`
/// makes the pictures anew.
struct WelcomeSky: View {
    var body: some View {
        LinearGradient(stops: [
            .init(color: Color(0x01aefb, 0x123a94), location: 0),
            .init(color: Color(0x0b7cf6, 0x0b1d55), location: 0.48),
            .init(color: Color(0x0033e9, 0x050a22), location: 1),
        ], startPoint: .top, endPoint: .bottom)
            .accessibilityHidden(true)
    }
}

/// The envelope with the name under it. They are a drawing, and stay the same size when the text of
/// the phone grows.
struct WelcomeMark: View {
    /// How far down the screen the middle of the mark is, as a share of its height.
    static let middle: CGFloat = 0.393

    var isStill = false
    var isPaused = false
    var hasFlownOff = false

    var body: some View {
        VStack(spacing: 24) {
            Envelope(
                width: 232, drift: isStill ? .resting : .floating, isPaused: isPaused,
                paper: Color(0xffffff, 0xdfe9ff), wind: .white.opacity(0.92)
            )
                .scaleEffect(hasFlownOff ? 0.6 : 1)
                .rotationEffect(.degrees(hasFlownOff ? -20 : 0))
                .offset(hasFlownOff ? CGSize(width: 330, height: -300) : .zero)
            Text(verbatim: "Waft")
                .font(.system(size: 54, weight: .bold, design: .rounded))
                .foregroundStyle(.white)
                .modifier(Slant())
                .accessibilityAddTraits(.isHeader)
        }
        .fixedSize()
    }
}

/// Leans letters forward like the name in Waft's icon. The rounded typeface has no italics.
private struct Slant: GeometryEffect {
    func effectValue(size: CGSize) -> ProjectionTransform {
        // Around the middle of the letters, which stays where it is.
        let lean = tan(14 * CGFloat.pi / 180)
        return ProjectionTransform(CGAffineTransform(a: 1, b: 0, c: -lean, d: 1, tx: lean * size.height * 0.53, ty: 0))
    }
}

/// Strokes of wind across the whole screen, which slowly draw on.
struct WelcomeWind: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var isBlowing = false
    @State private var isHere = false

    var body: some View {
        ZStack {
            ForEach(0..<Gust.count, id: \.self) { index in
                let line = StrokeStyle(lineWidth: 1.5, lineCap: .round, dash: [420], dashPhase: isBlowing ? 780 : 930)
                Gust(index: index)
                    .stroke(.white.opacity(0.34), style: line)
                    .animation(reduceMotion ? nil : .easeInOut(duration: index.isMultiple(of: 2) ? 7 : 9).repeatForever(), value: isBlowing)
            }
        }
        .opacity(isHere ? 1 : 0)
        .onAppear {
            isBlowing = !reduceMotion
            withAnimation(.easeOut(duration: 0.8)) { isHere = true }
        }
        .accessibilityHidden(true)
    }
}

/// One stroke of wind.
private struct Gust: Shape {
    static let count = 5

    var index: Int

    func path(in rect: CGRect) -> Path {
        var path = Path()
        switch index {
        case 0:
            path.move(to: CGPoint(x: -20, y: 210))
            path.addCurve(to: CGPoint(x: 240, y: 196), control1: CGPoint(x: 70, y: 170), control2: CGPoint(x: 160, y: 178))
            path.addCurve(to: CGPoint(x: 430, y: 176), control1: CGPoint(x: 320, y: 214), control2: CGPoint(x: 360, y: 206))
        case 1:
            path.move(to: CGPoint(x: -30, y: 300))
            path.addCurve(to: CGPoint(x: 184, y: 298), control1: CGPoint(x: 50, y: 278), control2: CGPoint(x: 120, y: 286))
        case 2:
            path.move(to: CGPoint(x: 190, y: 640))
            path.addCurve(to: CGPoint(x: 422, y: 594), control1: CGPoint(x: 270, y: 614), control2: CGPoint(x: 340, y: 618))
        case 3:
            path.move(to: CGPoint(x: -20, y: 720))
            path.addCurve(to: CGPoint(x: 280, y: 706), control1: CGPoint(x: 100, y: 750), control2: CGPoint(x: 200, y: 728))
        default:
            path.move(to: CGPoint(x: 250, y: 120))
            path.addCurve(to: CGPoint(x: 420, y: 96), control1: CGPoint(x: 310, y: 102), control2: CGPoint(x: 360, y: 108))
        }
        return path.applying(CGAffineTransform(scaleX: rect.width / 402, y: rect.height / 874))
    }
}
