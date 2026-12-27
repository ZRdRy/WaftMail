import Testing
import UIKit
@testable import Waft

struct SiteIconsTests {
    @Test(arguments: [
        ("Alex@Lumen.Example", "lumen.example"), ("a@b@mail.example.org.", "mail.example.org"), ("someone@localhost", nil), ("no-at-sign", nil),
    ])
    func theDomainStandsAfterTheLastAt(address: String, domain: String?) {
        #expect(SiteIcons.domain(of: address) == domain)
    }

    /// Which icons of websites fill a tile, and which stand on white in it.
    @Test func onlyAFullSquareFillsATile() {
        func icon(_ shape: (CGRect) -> UIBezierPath) -> SiteIcons.Icon {
            let square = CGRect(x: 0, y: 0, width: 64, height: 64)
            let format = UIGraphicsImageRendererFormat()
            format.scale = 1
            return SiteIcons.Icon(UIGraphicsImageRenderer(bounds: square, format: format).image { _ in
                UIColor.systemRed.setFill()
                shape(square).fill()
            })
        }
        #expect(icon { UIBezierPath(rect: $0) }.isSquare)
        #expect(icon { UIBezierPath(roundedRect: $0, cornerRadius: 14) }.isSquare)
        #expect(!icon { UIBezierPath(ovalIn: $0) }.isSquare)
        #expect(!icon { UIBezierPath(rect: $0.insetBy(dx: 6, dy: 6)) }.isSquare)
    }

    /// The known services bring their own icon, large enough for the largest tile.
    @Test(arguments: ProviderKind.allCases)
    func theIconOfAServiceFillsATile(service: ProviderKind) throws {
        guard let name = service.picture else {
            #expect(service == .customImap || service == .demo)
            return
        }
        let picture = try #require(UIImage(named: name))
        #expect(SiteIcons.Icon(picture).isSquare)
        #expect(picture.size.width >= 66)
    }
}
