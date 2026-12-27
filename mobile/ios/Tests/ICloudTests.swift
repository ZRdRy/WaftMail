import Testing
import UIKit
@testable import Waft

/// Sync through iCloud as the phone shows it, with the fictional iCloud of the demo.
@MainActor @Suite(.serialized) struct ICloudTests {
    let app = AppModel.shared

    init() async throws {
        #expect(try await comesTrue(within: 20) { if case .ready = app.phase { true } else { false } })
    }

    private func becomes(_ state: String) async throws -> ICloudStatus {
        try await app.core.demoICloud(state)
        return try await app.core.iCloudStatus()
    }

    @Test func everyStateIsUnderstood() async throws {
        let isPad = UIDevice.current.userInterfaceIdiom == .pad
        let off = try await becomes("off")
        #expect(off.access == .ready && !off.on && off.hold == nil && off.lastSyncedAt == nil)
        #expect(off.mailboxes.count == 3)
        #expect(off.devices.map(\.kind) == ["mac", isPad ? "iphone" : "ipad"])
        #expect(try await becomes("nothing").mailboxes.isEmpty)
        #expect(try await becomes("signedOut").access == .signedOut)

        let on = try await becomes("on")
        #expect(on.on && on.lastSyncedAt != nil && on.issue == nil)
        #expect(on.devices.filter(\.thisDevice).map(\.kind) == [isPad ? "ipad" : "iphone"])
        #expect(try await becomes("locked").hold == .key)
        #expect(try await !becomes("lockedOff").on)
        #expect(try await becomes("emptied").hold == .emptied)
        let trouble = try await becomes("trouble")
        #expect(trouble.issue != nil && !trouble.longTemplates.isEmpty && !trouble.longSignatures.isEmpty)
    }

    @Test func theAppFollowsTheMailCode() async throws {
        _ = try await becomes("off")
        #expect(try await comesTrue { app.iCloud.status?.on == false })
        app.iCloud.turnOn()
        #expect(app.iCloud.work == .turningOn)
        #expect(try await comesTrue { app.iCloud.isOn && app.iCloud.work == nil })
        app.iCloud.turnOff()
        #expect(try await comesTrue { !app.iCloud.isOn && app.iCloud.work == nil })
        #expect(app.iCloud.status?.mailboxes.count == 3)
        app.iCloud.turnOff(erasing: true)
        #expect(try await comesTrue { app.iCloud.status?.mailboxes.isEmpty == true && app.iCloud.work == nil })
        app.iCloud.upload()
        #expect(try await comesTrue { app.iCloud.isOn && app.iCloud.work == nil })
        #expect(app.accounts.count == 3)
    }

    @Test func onlyMailboxesThatAreMissingHereAreOffered() {
        var status = ICloudStatus(access: .ready, on: false, mailboxes: ["yuan@studio.example", "Yuan.Chen@gmail.com"])
        #expect(status.waiting(besides: ["yuan.chen@gmail.com"]) == ["yuan@studio.example"])
        #expect(status.waiting(besides: []).count == 2)
        status.on = true
        #expect(status.waiting(besides: []).isEmpty)
    }

    @Test func aSettingOfAnotherDeviceIsTakenOver() async throws {
        let before = app.settings.archiveAfterReply
        var saved = try await app.core.settings()
        saved.archiveAfterReply = !before
        _ = try await app.core.saveSettings(saved)
        #expect(try await comesTrue {
            await app.reload()
            return app.settings.archiveAfterReply == !before
        })
        app.updateSettings { $0.archiveAfterReply = before }
        #expect(try await comesTrue { try await app.core.settings().archiveAfterReply == before })
    }
}
