import SwiftUI
import Testing
import UIKit
@testable import Waft

/// What iOS shows before the app draws anything has to be what the app draws first.
///
/// The launch screen is made of pictures of the welcome page. After a change to the page, run these
/// tests once with `TEST_RUNNER_DRAW_LAUNCH_SCREEN=1` in the environment of `xcodebuild`: they draw
/// the pictures anew, into the asset catalog.
@MainActor struct LaunchTests {
    private static let looks: [ColorScheme] = [.light, .dark]
    /// The smallest iPhone, the usual one and the largest, an iPhone Duo closed and open, an iPad.
    /// All of them even: half a point cannot be compared here.
    private static let screens = [
        CGSize(width: 375, height: 667), CGSize(width: 402, height: 874), CGSize(width: 440, height: 956),
        CGSize(width: 466, height: 678), CGSize(width: 950, height: 668), CGSize(width: 1376, height: 1032),
    ]

    @Test(.enabled(if: ProcessInfo.processInfo.environment["DRAW_LAUNCH_SCREEN"] != nil), arguments: looks)
    func drawPictures(look: ColorScheme) throws {
        let catalog = URL(filePath: #filePath).deletingLastPathComponent().appending(path: "../Resources/Assets.xcassets").standardized
        let pictures: [(String, CGFloat, any View)] = [
            ("LaunchSky", 1, WelcomeSky().frame(width: 4, height: 874)),
            ("LaunchMark", 3, WelcomeMark(isStill: true).frame(width: 320, height: 320)),
        ]
        for (name, scale, view) in pictures {
            let renderer = ImageRenderer(content: AnyView(view.environment(\.colorScheme, look)))
            renderer.scale = scale
            let drawn = try #require(renderer.cgImage)
            let context = try #require(CGContext(
                data: nil, width: drawn.width, height: drawn.height, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
            ))
            context.draw(drawn, in: CGRect(x: 0, y: 0, width: drawn.width, height: drawn.height))
            let picture = try #require(context.makeImage().flatMap { UIImage(cgImage: $0).pngData() })
            try picture.write(to: catalog.appending(path: "\(name).imageset/\(look == .dark ? "dark" : "light").png"))
        }
    }

    @Test(arguments: looks, screens)
    func theLaunchScreenIsTheFirstPicture(look: ColorScheme, screen: CGSize) throws {
        let launch = try #require(UIStoryboard(name: "LaunchScreen", bundle: .main).instantiateInitialViewController())
        let first = UIHostingController(rootView: GeometryReader { space in
            WelcomeMark(isStill: true).position(x: space.size.width / 2, y: space.size.height * WelcomeMark.middle)
        }.background { WelcomeSky() }.ignoresSafeArea())
        let shown = try pixels(of: launch, look: look, on: screen), drawn = try pixels(of: first, look: look, on: screen)
        let apart = zip(shown, drawn).map { abs(Int($0) - Int($1)) }
        #expect(apart.reduce(0, +) / apart.count < 1)
        // One point off to any side, the outlines would be worse by far.
        let outlines = outlines(shown, drawn)
        for step in [1, -1, Int(screen.width), -Int(screen.width)] {
            #expect(self.outlines(shown, drawn, movedBy: step) > 2 * outlines)
        }
    }

    /// How far two pictures are apart where that is plain to see, the second one moved by some
    /// points in reading order.
    private func outlines(_ first: [UInt8], _ second: [UInt8], movedBy step: Int = 0) -> Int {
        let points = max(0, step)..<min(first.count, first.count + step)
        return points.reduce(0) { sum, point in
            let apart = abs(Int(first[point - step]) - Int(second[point]))
            return apart > 48 ? sum + apart : sum
        }
    }

    /// One grey value per point.
    private func pixels(of controller: UIViewController, look: ColorScheme, on screen: CGSize) throws -> [UInt8] {
        let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(origin: .zero, size: screen)
        window.overrideUserInterfaceStyle = look == .dark ? .dark : .light
        window.rootViewController = controller
        window.isHidden = false
        defer { window.isHidden = true }
        window.layoutIfNeeded()
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let picture = UIGraphicsImageRenderer(bounds: window.bounds, format: format).image { _ in
            window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
        }
        var grey = [UInt8](repeating: 0, count: Int(screen.width * screen.height))
        let context = try #require(CGContext(
            data: &grey, width: Int(screen.width), height: Int(screen.height), bitsPerComponent: 8, bytesPerRow: Int(screen.width),
            space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue
        ))
        context.draw(try #require(picture.cgImage), in: window.bounds)
        return grey
    }
}
