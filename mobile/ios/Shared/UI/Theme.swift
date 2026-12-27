import SwiftUI

nonisolated extension Color {
    init(hex: UInt32, opacity: Double = 1) {
        self.init(.sRGB, red: Double(hex >> 16 & 0xff) / 255, green: Double(hex >> 8 & 0xff) / 255, blue: Double(hex & 0xff) / 255, opacity: opacity)
    }

    /// A colour as the mail code stores it, such as `#0D9488`.
    init?(css: String?) {
        guard let css, css.hasPrefix("#"), let hex = UInt32(css.dropFirst(), radix: 16), css.count == 7 else { return nil }
        self.init(hex: hex)
    }

    /// A colour for light and one for dark.
    init(light: Color, dark: Color) {
        self.init(uiColor: UIColor { $0.userInterfaceStyle == .dark ? UIColor(dark) : UIColor(light) })
    }

    init(_ light: UInt32, _ dark: UInt32) { self.init(light: Color(hex: light), dark: Color(hex: dark)) }
}

/// The colours of the app; the desktop app's, with Waft's sky.
nonisolated private enum Palette {
    static let paper = Color(0xffffff, 0x121316)
    static let group = Color(0xf2f4f8, 0x0e0f12)
    static let card = Color(0xffffff, 0x1c1e24)
    static let raised = Color(0xffffff, 0x24262d)
    static let sheet = Color(0xf3f4f8, 0x17181d)
    static let sheetCard = Color(0xffffff, 0x23252c)
    static let ink = Color(0x18181c, 0xeceef2)
    static let ink2 = Color(0x585963, 0xa3a6b1)
    static let ink3 = Color(0x7f808a, 0x80838f)
    static let ink4 = Color(0xb4b5be, 0x565a66)
    static let hairline = Color(light: Color(hex: 0x0f121c, opacity: 0.1), dark: Color(hex: 0xffffff, opacity: 0.09))
    static let wash = Color(light: Color(hex: 0x0f121c, opacity: 0.05), dark: Color(hex: 0xffffff, opacity: 0.065))
    static let wash2 = Color(light: Color(hex: 0x0f121c, opacity: 0.09), dark: Color(hex: 0xffffff, opacity: 0.12))
    static let brand = Color(0x2563eb, 0x3b82f6)
    static let brandText = Color(0x1d4ed8, 0x7cb3ff)
    static let brandSoft = Color(light: Color(hex: 0x2563eb, opacity: 0.1), dark: Color(hex: 0x3b82f6, opacity: 0.17))
    static let amber = Color(0xd97706, 0xf59e0b)
    static let amberSoft = Color(light: Color(hex: 0xd97706, opacity: 0.12), dark: Color(hex: 0xf59e0b, opacity: 0.15))
    static let positive = Color(0x16a34a, 0x34d399)
    static let positiveSoft = Color(light: Color(hex: 0x16a34a, opacity: 0.12), dark: Color(hex: 0x34d399, opacity: 0.14))
    static let danger = Color(0xdc2626, 0xf87171)
    static let dangerSoft = Color(light: Color(hex: 0xdc2626, opacity: 0.085), dark: Color(hex: 0xf87171, opacity: 0.13))
    static let violet = Color(0x6d4fd8, 0xa78bfa)
    static let skyTop = Color(0xcfe9ff, 0x142c69)
    static let skyBottom = Color(0xe9f5ff, 0x131c3a)
    static let breeze = Color(light: Color(hex: 0x2578eb, opacity: 0.2), dark: Color(hex: 0x8cb9ff, opacity: 0.2))
    static let toggleOn = Color(0x16a34a, 0x22a06b)
}

nonisolated extension ShapeStyle where Self == Color {
    /// The page behind mail.
    static var paper: Color { Palette.paper }
    /// The page behind groups of cards (mailboxes, settings).
    static var group: Color { Palette.group }
    static var card: Color { Palette.card }
    static var raised: Color { Palette.raised }
    /// The background of a sheet, and of the cards on one.
    static var sheet: Color { Palette.sheet }
    static var sheetCard: Color { Palette.sheetCard }
    /// Text: main, secondary, supporting, placeholder.
    static var ink: Color { Palette.ink }
    static var ink2: Color { Palette.ink2 }
    static var ink3: Color { Palette.ink3 }
    static var ink4: Color { Palette.ink4 }
    static var hairline: Color { Palette.hairline }
    /// Soft fills, and the fill of something pressed.
    static var wash: Color { Palette.wash }
    static var wash2: Color { Palette.wash2 }
    static var brand: Color { Palette.brand }
    static var brandText: Color { Palette.brandText }
    static var brandSoft: Color { Palette.brandSoft }
    static var amber: Color { Palette.amber }
    static var amberSoft: Color { Palette.amberSoft }
    static var positive: Color { Palette.positive }
    static var positiveSoft: Color { Palette.positiveSoft }
    static var danger: Color { Palette.danger }
    static var dangerSoft: Color { Palette.dangerSoft }
    static var violet: Color { Palette.violet }
    static var skyTop: Color { Palette.skyTop }
    static var skyBottom: Color { Palette.skyBottom }
    static var breeze: Color { Palette.breeze }
    static var toggleOn: Color { Palette.toggleOn }
}

extension View {
    /// The system font at a designed size, which still grows with the reader's text size.
    func font(_ size: CGFloat, _ weight: Font.Weight = .regular, design: Font.Design = .default) -> some View {
        modifier(SizedFont(size: size, weight: weight, design: design))
    }
}

private struct SizedFont: ViewModifier {
    @ScaledMetric private var scale: CGFloat = 1
    var size: CGFloat
    var weight: Font.Weight
    var design: Font.Design

    func body(content: Content) -> some View {
        content.font(.system(size: size * scale, weight: weight, design: design))
    }
}

extension Text {
    /// A sentence with a name, an address or typed words in it. `Text("…\(name)")` reads them as
    /// Markdown: an address becomes a link, and stars disappear.
    init(plain sentence: LocalizedStringResource) { self.init(verbatim: String(localized: sentence)) }
}

/// The app's movements: no bounce, except after a throw.
nonisolated enum Motion {
    static let standard = Animation.spring(response: 0.36, dampingFraction: 1)
    static let quick = Animation.spring(response: 0.26, dampingFraction: 1)
    static let thrown = Animation.spring(response: 0.36, dampingFraction: 0.82)
}

enum Haptic {
    static func tap() { UIImpactFeedbackGenerator(style: .light).impactOccurred() }
    static func tick() { UISelectionFeedbackGenerator().selectionChanged() }
    static func success() { UINotificationFeedbackGenerator().notificationOccurred(.success) }
    static func warning() { UINotificationFeedbackGenerator().notificationOccurred(.warning) }
}
