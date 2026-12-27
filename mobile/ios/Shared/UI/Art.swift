import SwiftUI

/// Waft's sky with a few strokes of wind, behind the large titles. It scrolls with the page:
/// give it how far the page has scrolled.
struct Sky: View {
    /// How far below the top of the screen the blue has faded out.
    var height: CGFloat = 354
    var scrolled: CGFloat = 0

    var body: some View {
        // Tall enough above the screen that pulling the page down shows more of it.
        LinearGradient(stops: [
            .init(color: .skyTop, location: 0.58),
            .init(color: .skyBottom, location: 0.82),
            .init(color: .skyBottom.opacity(0), location: 1),
        ], startPoint: .top, endPoint: .bottom)
            .frame(height: height + 420)
            .overlay(alignment: .bottom) {
                Breeze()
                    .stroke(Color.breeze, style: StrokeStyle(lineWidth: 1.4, lineCap: .round))
                    .frame(height: 210)
                    .offset(y: -(height - 330 + 118))
            }
            .offset(y: -420 - scrolled)
            .frame(maxHeight: .infinity, alignment: .top)
            .ignoresSafeArea()
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }
}

struct Breeze: Shape {
    func path(in rect: CGRect) -> Path {
        var path = Path()
        path.move(to: CGPoint(x: 214, y: 66))
        path.addCurve(to: CGPoint(x: 342, y: 64), control1: CGPoint(x: 258, y: 50), control2: CGPoint(x: 306, y: 52))
        path.addCurve(to: CGPoint(x: 412, y: 60), control1: CGPoint(x: 378, y: 76), control2: CGPoint(x: 394, y: 70))
        path.move(to: CGPoint(x: 262, y: 92))
        path.addCurve(to: CGPoint(x: 360, y: 92), control1: CGPoint(x: 300, y: 82), control2: CGPoint(x: 332, y: 84))
        path.addCurve(to: CGPoint(x: 412, y: 90), control1: CGPoint(x: 388, y: 100), control2: CGPoint(x: 398, y: 96))
        path.move(to: CGPoint(x: -10, y: 26))
        path.addCurve(to: CGPoint(x: 94, y: 27), control1: CGPoint(x: 30, y: 13), control2: CGPoint(x: 64, y: 17))
        path.move(to: CGPoint(x: 300, y: 34))
        path.addCurve(to: CGPoint(x: 362, y: 31), control1: CGPoint(x: 322, y: 26), control2: CGPoint(x: 344, y: 26))
        return path.applying(CGAffineTransform(scaleX: rect.width / 402, y: rect.height / 210))
    }
}

/// The envelope of Waft's icon, drifting on a gust.
struct Envelope: View {
    enum Drift {
        case still
        /// Still, in the pose a drift begins with.
        case resting
        case floating, hurrying
    }

    var width: CGFloat = 104
    var drift = Drift.still
    /// Hangs in the air where it is.
    var isPaused = false
    var paper = Color.white
    var wind = Color(hex: 0x7dbbff)
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var clock = FrameClock()

    var body: some View {
        if drift == .still {
            drawing(gust: 1)
        } else if drift == .resting || reduceMotion {
            pose(lift: 0, gust: 1)
        } else {
            let period = drift == .floating ? 3.6 : 0.9
            TimelineView(.animation(paused: isPaused)) { timeline in
                let phase = clock.time(at: timeline.date).truncatingRemainder(dividingBy: period) / period
                pose(lift: (1 - cos(phase * 2 * .pi)) / 2, gust: drift == .hurrying ? phase : 1)
            }
        }
    }

    private var scale: CGFloat { width / 104 }

    private func pose(lift: Double, gust: Double) -> some View {
        drawing(gust: gust).rotationEffect(.degrees(-2 + 5 * lift)).offset(x: 5 * lift * scale, y: -5 * lift * scale)
    }

    private func drawing(gust: Double) -> some View {
        ZStack {
            EnvelopeShape(part: .paper).fill(paper).shadow(color: Color(hex: 0x1e50be, opacity: 0.24), radius: 6 * scale, y: 7 * scale)
            EnvelopeShape(part: .fold).stroke(Color(hex: 0x2f8dfb), style: StrokeStyle(lineWidth: 4.35 * scale, lineCap: .round, lineJoin: .round))
            EnvelopeShape(part: .wind)
                .trim(from: gust < 1 ? max(0, gust * 1.6 - 0.6) : 0, to: gust < 1 ? min(1, gust * 1.6) : 1)
                .stroke(wind, style: StrokeStyle(lineWidth: 2.6 * scale, lineCap: .round))
        }
        .frame(width: 104 * scale, height: 83 * scale)
        .accessibilityHidden(true)
    }
}

/// The envelope again, as far open as an iPhone Duo is: 0 shut, 1 with its letter looking out.
struct OpeningEnvelope: View, Animatable {
    var openness: Double
    var width: CGFloat = 150

    nonisolated var animatableData: Double {
        get { openness }
        set { openness = newValue }
    }

    var body: some View {
        Canvas { context, size in
            // In the space of the other envelope, with room around it for the flap and the shadow.
            context.scaleBy(x: size.width / 140, y: size.width / 140)
            context.translateBy(x: 10, y: 14)
            draw(in: context, CGRect(x: 0, y: 0, width: 120, height: 96))
        }
        .frame(width: width, height: width * 124 / 140)
        .accessibilityHidden(true)
    }

    private static let paper = Color(0xe2edff, 0xdfe9ff), inside = Color(0xb9d2fa, 0xa6c1ef), seam = Color(0xbcd4f9, 0xaec8f1)
    private static let line = Color(hex: 0x2f8dfb), wind = Color(hex: 0x7dbbff), shade = Color(hex: 0x1e50be, opacity: 0.22)

    private func draw(in context: GraphicsContext, _ space: CGRect) {
        // Wide open where the display is a book, and only a little more when it is flat.
        let turned = 165 * sin(openness * .pi / 2), down = cos(turned * .pi / 180)
        func path(_ part: EnvelopeShape.Part) -> Path { EnvelopeShape(part: part).path(in: space) }
        func flap(_ colour: Color) {
            // Its line begins at the corners while it is shut, and behind the paper once it is up.
            let hidden = 0.04 * min(1, 1 - down)
            context.fill(path(.flap(down)), with: .color(colour))
            context.stroke(
                path(.flap(down)).trimmedPath(from: hidden, to: 1 - hidden), with: .color(Self.line),
                style: StrokeStyle(lineWidth: 5, lineCap: .round, lineJoin: .round)
            )
        }

        if down < 0 { flap(Self.inside) }
        var shaded = context
        shaded.addFilter(.shadow(color: Self.shade, radius: 7, y: 8))
        shaded.fill(path(.paper), with: .color(Self.paper.mix(with: Self.inside, by: min(1, openness * 4))))

        var letter = context
        letter.translateBy(x: 60, y: 30 - 27 * openness)
        letter.rotate(by: .degrees(-7.85))
        var lifted = letter
        lifted.addFilter(.shadow(color: Self.shade, radius: 2.5, y: 1))
        lifted.fill(Path(roundedRect: CGRect(x: -30, y: 0, width: 60, height: 36 + 27 * openness), cornerRadius: 5, style: .continuous), with: .color(.white))
        for (y, length) in [(9.0, 22.0), (17.0, 43.0), (25.0, 35.0)] {
            letter.fill(Path(roundedRect: CGRect(x: -21.5, y: y, width: length, height: 3.6), cornerRadius: 1.8), with: .color(Self.seam))
        }

        context.fill(path(.front), with: .color(Self.paper))
        if down >= 0 { flap(Self.paper) }
        context.stroke(path(.wind), with: .color(Self.wind), style: StrokeStyle(lineWidth: 3, lineCap: .round))
    }
}

/// Time that passes only while there are frames. When the app has been too busy to draw, as when it
/// opens, what floats goes on from where it was.
private final class FrameClock {
    private var time = 0.0
    private var last: Date?

    func time(at now: Date) -> Double {
        if let last { time += min(max(0, now.timeIntervalSince(last)), 0.05) }
        last = now
        return time
    }
}

private struct EnvelopeShape: Shape {
    enum Part {
        case paper, fold, wind
        /// What the letter is behind: the paper below the edges of the shut flap.
        case front
        /// How far the flap reaches down: 1 shut, 0 straight at the reader, -1 all the way up.
        case flap(CGFloat)
    }

    var part: Part

    func path(in rect: CGRect) -> Path {
        var path = Path()
        switch part {
        case .paper:
            path.move(to: CGPoint(x: 18, y: 31))
            path.addCurve(to: CGPoint(x: 30, y: 19), control1: CGPoint(x: 19, y: 24), control2: CGPoint(x: 23, y: 20))
            path.addLine(to: CGPoint(x: 88, y: 11))
            path.addCurve(to: CGPoint(x: 102, y: 23), control1: CGPoint(x: 96, y: 10), control2: CGPoint(x: 102, y: 15))
            path.addLine(to: CGPoint(x: 101, y: 61))
            path.addCurve(to: CGPoint(x: 89, y: 74), control1: CGPoint(x: 101, y: 68), control2: CGPoint(x: 96, y: 73))
            path.addLine(to: CGPoint(x: 29, y: 81))
            path.addCurve(to: CGPoint(x: 16, y: 70), control1: CGPoint(x: 22, y: 82), control2: CGPoint(x: 16, y: 77))
            path.closeSubpath()
        case .front:
            path = Self(part: .flap(1)).path(in: CGRect(x: 0, y: 0, width: 120, height: 96))
            for (x, y) in [(130, 19), (130, 96), (-10, 96), (-10, 28)] { path.addLine(to: CGPoint(x: x, y: y)) }
            path.closeSubpath()
            path = path.intersection(Self(part: .paper).path(in: CGRect(x: 0, y: 0, width: 120, height: 96)))
        case .flap(let down):
            // Its tip turns around the line between the shoulders.
            func turned(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
                let edge = 28 - (x - 19) * 9 / 82
                return CGPoint(x: x, y: edge + (y - edge) * down)
            }
            path.move(to: CGPoint(x: 19, y: 28))
            path.addLine(to: turned(53, 51))
            path.addCurve(to: turned(67, 50), control1: turned(58, 55), control2: turned(63, 54))
            path.addLine(to: CGPoint(x: 101, y: 19))
        case .fold:
            path.move(to: CGPoint(x: 19, y: 28))
            path.addLine(to: CGPoint(x: 53, y: 51))
            path.addCurve(to: CGPoint(x: 67, y: 50), control1: CGPoint(x: 58, y: 55), control2: CGPoint(x: 63, y: 54))
            path.addLine(to: CGPoint(x: 101, y: 19))
        case .wind:
            path.move(to: CGPoint(x: 16, y: 88))
            path.addCurve(to: CGPoint(x: 54, y: 84), control1: CGPoint(x: 29, y: 93), control2: CGPoint(x: 41, y: 91))
            path.move(to: CGPoint(x: 4, y: 44))
            path.addLine(to: CGPoint(x: 13, y: 44))
            path.move(to: CGPoint(x: 0, y: 58))
            path.addLine(to: CGPoint(x: 13, y: 58))
        }
        return path.applying(CGAffineTransform(scaleX: rect.width / 120, y: rect.height / 96))
    }
}

/// What a page says when there is nothing on it.
struct BlankState: View {
    var title: Text
    var detail: Text?
    var isSmall = false

    init(_ title: Text, detail: Text? = nil, isSmall: Bool = false) {
        self.title = title
        self.detail = detail
        self.isSmall = isSmall
    }

    var body: some View {
        VStack(spacing: 0) {
            if !isSmall { Envelope(paper: Color(0xe2edff, 0xdfe9ff)).padding(.bottom, 18) }
            title.font(isSmall ? 17 : 19, .semibold).foregroundStyle(.ink)
            detail?.font(15).foregroundStyle(.ink3).lineSpacing(2).balanced().padding(.top, 5)
        }
        .multilineTextAlignment(.center)
        .padding(.horizontal, isSmall ? 20 : 40)
        .padding(.top, isSmall ? 34 : 84)
        .padding(.bottom, isSmall ? 34 : 60)
        .frame(maxWidth: .infinity)
    }
}
