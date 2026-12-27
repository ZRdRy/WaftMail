import Testing
import UIKit
import WebKit
@testable import Waft

/// The text of a mail follows the size chosen in the system and in the reader, on every device.
@MainActor @Suite(.serialized) struct TextSizeTests {
    private func height(_ size: Int, width: CGFloat, changedInPlace: Bool = false) async throws -> Double {
        let mail = MailBody(.letter("<p id=\"line\" style=\"margin:0\">Hello</p>"))
        await mail.load(AppModel.shared)
        var page = MailPage()
        if !changedInPlace { page.textSize = size }
        let view = MailWebView.next()
        view.frame = CGRect(x: 0, y: 0, width: width, height: 100)
        view.show(page, of: mail)
        view.layoutIfNeeded()
        for _ in 0..<400 where !mail.isDrawn { try await Task.sleep(for: .milliseconds(25)) }
        if changedInPlace { await view.run("waft.setTextSize(percent)", ["percent": size]) }
        return await view.run("return document.getElementById('line').getBoundingClientRect().height") as? Double ?? 0
    }

    @Test(arguments: [335, 480, 700, 1000] as [CGFloat]) func aLetterGrowsWithTheChosenSize(width: CGFloat) async throws {
        let usual = try await height(100, width: width)
        #expect(usual > 0)
        let larger = try await height(150, width: width), changed = try await height(150, width: width, changedInPlace: true)
        #expect(abs(larger / usual - 1.5) < 0.1, "\(larger) after \(usual)")
        #expect(abs(changed / usual - 1.5) < 0.1, "\(changed) after \(usual)")
    }
}
