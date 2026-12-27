import Foundation
import Observation

/// The same mailboxes, settings and texts on all of the user's devices, through their iCloud: how
/// that stands, and turning it on and off. The mail code does the work, on its own whenever
/// something changes.
@Observable final class ICloudSync {
    enum Work { case turningOn, turningOff, uploading }

    /// `nil` until it is known.
    private(set) var status: ICloudStatus?
    private(set) var work: Work?
    @ObservationIgnored private unowned let app: AppModel

    init(app: AppModel) { self.app = app }

    var isOn: Bool { status?.on == true }

    /// The mailboxes in iCloud that this device would get by turning sync on.
    var waiting: [String] { status?.waiting(besides: app.accounts.map(\.email)) ?? [] }

    func load() async {
        if let status = try? await app.core.iCloudStatus() { self.status = status }
    }

    /// Looks for changes now, not at the mail code's next chance.
    func sync() async {
        guard status?.access == .ready, work == nil else { return }
        if let status = try? await app.core.syncICloud() { self.status = status }
    }

    /// Keeps looking for as long as a page shows what is in iCloud: a device that has only just
    /// begun to use it is not told at once.
    func follow() async {
        if status == nil { await load() }
        while !Task.isCancelled {
            await sync()
            try? await Task.sleep(for: .seconds(20))
        }
    }

    /// This device takes over what is in iCloud, and adds what it has.
    func turnOn() {
        run(.turningOn) { [self] in
            let before = Set(app.accounts.map(\.id))
            status = try await app.core.turnOnICloud()
            await app.reload()
            let count = app.accounts.count { !before.contains($0.id) }
            if count > 0 { app.toasts.show("已从 iCloud 带回 \(count) 个邮箱", icon: "checkmark.icloud") }
        }
    }

    /// This device keeps what it has. `erasing` also deletes everything from iCloud, which stops
    /// sync on the other devices.
    func turnOff(erasing: Bool = false) {
        run(.turningOff) { [self] in status = try await app.core.turnOffICloud(erasing: erasing) }
    }

    /// Puts what this device has into iCloud, in the place of what may be there.
    func upload() {
        run(.uploading) { [self] in status = try await app.core.uploadToICloud() }
    }

    private func run(_ work: Work, _ steps: @escaping () async throws -> Void) {
        guard self.work == nil else { return }
        self.work = work
        let time = BackgroundTime("iCloud")
        app.attempt {
            defer {
                self.work = nil
                time.end()
            }
            try await steps()
        }
    }
}

nonisolated extension ICloudStatus {
    /// The mailboxes that a device with these `addresses` would get by turning sync on.
    func waiting(besides addresses: [String]) -> [String] {
        let here = Set(addresses.map { $0.lowercased() })
        return on ? [] : mailboxes.filter { !here.contains($0.lowercased()) }
    }
}
