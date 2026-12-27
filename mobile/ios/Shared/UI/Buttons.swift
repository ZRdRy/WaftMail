import SwiftUI

/// The wide button at the end of a sheet or a page.
struct WideButtonStyle: ButtonStyle {
    enum Kind { case prominent, soft, plain, destructive, destructiveSoft }

    var kind: Kind
    var height: CGFloat = 50
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(17, .semibold)
            .foregroundStyle(foreground)
            .padding(.horizontal, 22)
            .frame(maxWidth: .infinity, minHeight: height)
            .background(background, in: .capsule)
            .contentShape(.capsule)
            .contentShape(.hoverEffect, .capsule)
            .hoverEffect(.highlight, isEnabled: isEnabled)
            .opacity(isEnabled ? 1 : 0.4)
            .scaleEffect(configuration.isPressed ? 0.975 : 1)
            .animation(configuration.isPressed ? .easeOut(duration: 0.08) : Motion.standard, value: configuration.isPressed)
    }

    private var foreground: Color {
        switch kind {
        case .prominent, .destructive: .white
        case .soft: .ink
        case .plain: .brandText
        case .destructiveSoft: .danger
        }
    }

    private var background: Color {
        switch kind {
        case .prominent: .brand
        case .soft: .wash2
        case .plain: .clear
        case .destructive: .danger
        case .destructiveSoft: .dangerSoft
        }
    }
}

extension ButtonStyle where Self == WideButtonStyle {
    static func wide(_ kind: WideButtonStyle.Kind = .prominent) -> WideButtonStyle { WideButtonStyle(kind: kind) }
}

/// Anything tappable that has its own look: it gives a little under the finger.
struct PressableStyle: ButtonStyle {
    var scale: CGFloat = 0.95

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .contentShape(.rect)
            .hoverEffect(.highlight)
            .scaleEffect(configuration.isPressed ? scale : 1)
            .animation(configuration.isPressed ? .easeOut(duration: 0.08) : Motion.standard, value: configuration.isPressed)
    }
}

extension ButtonStyle where Self == PressableStyle {
    static var pressable: PressableStyle { PressableStyle() }
    static func pressable(_ scale: CGFloat) -> PressableStyle { PressableStyle(scale: scale) }
}

/// A round glass button with one icon, as in the toolbars, for places that have no toolbar.
struct GlassIconButton: View {
    var icon: String
    var label: LocalizedStringKey
    var size: CGFloat = 44
    var isProminent = false
    /// Shows that what it switches is on: the icon turns blue.
    var isOn = false
    var action: () -> Void

    init(_ label: LocalizedStringKey, icon: String, size: CGFloat = 44, isProminent: Bool = false, isOn: Bool = false, action: @escaping () -> Void) {
        self.icon = icon
        self.label = label
        self.size = size
        self.isProminent = isProminent
        self.isOn = isOn
        self.action = action
    }

    var body: some View {
        Button(action: action) { GlassIcon(icon, size: size, isProminent: isProminent, isOn: isOn) }
            .buttonStyle(.plain)
            .accessibilityLabel(label)
            .accessibilityAddTraits(isOn ? .isSelected : [])
    }
}

/// The look of `GlassIconButton`, for the label of a menu.
struct GlassIcon: View {
    var icon: String
    var size: CGFloat = 44
    var isProminent = false
    var isOn = false
    @Environment(\.isEnabled) private var isEnabled

    init(_ icon: String, size: CGFloat = 44, isProminent: Bool = false, isOn: Bool = false) {
        self.icon = icon
        self.size = size
        self.isProminent = isProminent
        self.isOn = isOn
    }

    var body: some View {
        Image(systemName: icon)
            .font(.system(size: size * 0.42, weight: .medium))
            .foregroundStyle(isProminent ? .white : isOn ? .brand : isEnabled ? .ink : .ink4)
            .frame(width: size, height: size)
            .contentShape(.circle)
            .glassEffect(isProminent ? .regular.tint(.brand).interactive() : .regular.interactive(), in: .circle)
    }
}
