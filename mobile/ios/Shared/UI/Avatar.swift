import SwiftUI

/// The first letter of a name on one of seven colours, always the same one for an address.
struct Avatar: View {
    var name: String
    var email: String
    var size: CGFloat = 42

    var body: some View {
        let tone = Self.tones[Self.tone(of: email.isEmpty ? name : email)]
        Text(Self.initials(of: name.isEmpty ? email : name))
            .font(.system(size: size * 0.405, weight: .semibold))
            .foregroundStyle(tone.text)
            .frame(width: size, height: size)
            .background(tone.fill, in: .circle)
            .accessibilityHidden(true)
    }

    private static let tones: [(fill: Color, text: Color)] = [
        (Color(0xe6f1fe, 0x12304f), Color(0x0066cc, 0x6eb8ff)),
        (Color(0xe6f5ec, 0x133529), Color(0x15803d, 0x5eeab0)),
        (Color(0xefe9fe, 0x2c2550), Color(0x6d28d9, 0xc4b5fd)),
        (Color(0xfef3dc, 0x3c2f12), Color(0xb45309, 0xfcd34d)),
        (Color(0xfce8ee, 0x40202f), Color(0xbe185d, 0xf9a8d4)),
        (Color(0xe3f6f4, 0x123734), Color(0x0f766e, 0x5eead4)),
        (Color(0xe8ecfd, 0x252b55), Color(0x4338ca, 0xa5b4fc)),
    ]

    private static func tone(of key: String) -> Int {
        let hash = key.reduce(Int32(0)) { $0 &* 31 &+ Int32($1.utf16.first ?? 0) }
        return Int(hash.magnitude % 7)
    }

    /// One character, or the first letters of two words in Latin script.
    private static func initials(of name: String) -> String {
        guard let first = name.first else { return "?" }
        guard first.isASCII else { return String(first) }
        return name.split(separator: " ").prefix(2).compactMap(\.first).map(String.init).joined().uppercased()
    }
}

/// The icon of a mail service. It fills its tile, as the icon of an app does on the home screen.
/// A mailbox on a domain of its own shows the icon of its website, if there is one.
struct ProviderIcon: View {
    var provider: ProviderKind
    var email = ""
    var size: CGFloat = 30
    /// Of the corners.
    var radius: CGFloat?

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: radius ?? size * 0.3, style: .continuous)
        picture
            .frame(width: size, height: size)
            // Under the icons of websites that have no ground of their own.
            .background(Color(0xffffff, 0xeef1f6))
            .clipShape(shape)
            .overlay { shape.strokeBorder(Color.hairline, lineWidth: 0.5) }
            .accessibilityHidden(true)
    }

    @ViewBuilder private var picture: some View {
        if provider == .customImap, let icon = SiteIcons.shared.icon(of: email) {
            Image(uiImage: icon.image).resizable().scaledToFit().padding(icon.isSquare ? 0 : size * 0.13)
        } else if let name = provider.picture {
            Image(name).resizable()
        } else {
            Image(systemName: "envelope.fill")
                .font(.system(size: size * 0.44))
                .foregroundStyle(.white)
                .frame(width: size, height: size)
                .background(Color(0x7c8ba6, 0x5a6a86).gradient)
        }
    }
}

extension ProviderKind {
    /// Its own icon, from the App Store or its website. A mailbox of no known service has none.
    var picture: String? {
        switch self {
        case .exmailQq: "Providers/exmail"
        case .aliyunQiye: "Providers/aliyun"
        case .customImap, .demo: nil
        default: "Providers/\(rawValue)"
        }
    }
}
