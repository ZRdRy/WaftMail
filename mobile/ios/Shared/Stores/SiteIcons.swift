import Observation
import UIKit

/// The website icons of mailboxes on a domain of their own, asked for once while the app runs.
@Observable final class SiteIcons {
    static let shared = SiteIcons()

    struct Icon {
        var image: UIImage
        /// It covers its whole square, as the icon of an app does, and can fill a tile. The others
        /// stand on the white of a page.
        var isSquare: Bool

        init(_ image: UIImage) {
            self.image = image
            isSquare = Self.fillsSquare(image)
        }

        /// Whether nothing shines through in the middle of the sides. The corners may be round, but not
        /// all of it.
        private static func fillsSquare(_ image: UIImage) -> Bool {
            guard let picture = image.cgImage, abs(picture.width - picture.height) <= 2 else { return false }
            let side = 32, last = side - 1
            var pixels = [UInt8](repeating: 0, count: side * side * 4)
            guard let context = CGContext(
                data: &pixels, width: side, height: side, bitsPerComponent: 8, bytesPerRow: side * 4, space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
            ) else { return false }
            context.draw(picture, in: CGRect(x: 0, y: 0, width: side, height: side))
            func isOpaque(_ x: Int, _ y: Int) -> Bool { pixels[(y * side + x) * 4 + 3] > 240 }
            return [side * 3 / 8, side / 2, side * 5 / 8].allSatisfy { isOpaque($0, 0) && isOpaque($0, last) && isOpaque(0, $0) && isOpaque(last, $0) }
        }
    }

    private var icons: [String: Icon] = [:]
    @ObservationIgnored private var asked: Set<String> = []

    func icon(of email: String) -> Icon? { Self.domain(of: email).flatMap { icons[$0] } }

    func load(for accounts: [Account], from core: CoreClient) {
        for account in accounts where account.provider == .customImap {
            guard let domain = Self.domain(of: account.email), asked.insert(domain).inserted else { continue }
            Task {
                if let png = try? await core.domainIcon(domain), let image = UIImage(data: png) { icons[domain] = Icon(image) }
            }
        }
    }

    nonisolated static func domain(of email: String) -> String? {
        guard let at = email.lastIndex(of: "@") else { return nil }
        var domain = email[email.index(after: at)...].trimmingCharacters(in: .whitespaces).lowercased()
        if domain.hasSuffix(".") { domain.removeLast() }
        return domain.contains(".") ? domain : nil
    }
}
