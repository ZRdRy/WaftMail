import Foundation
import Testing
@testable import Waft

/// When the mail is covered, and what happens to what was asked for meanwhile.
@MainActor @Suite(.serialized) struct SystemLockTests {
    let app = AppModel.shared
    let lock = AppLock { _ in true }

    init() async throws { try #require(await app.isOpened()) }

    private func leave() {
        lock.willLeaveFront()
        lock.didLeaveScreen()
    }

    private func comeBack() {
        lock.willReturnToScreen()
        lock.didComeToFront()
    }

    private func isOpen(after seconds: Double = 3) async throws -> Bool {
        for _ in 0..<Int(seconds * 50) where lock.state != .open { try await Task.sleep(for: .milliseconds(20)) }
        return lock.state == .open
    }

    @Test func withoutTheLockNothingIsCovered() {
        app.prefs.lock = false
        lock.start()
        lock.willLeaveFront()
        #expect(!lock.isCovered)
        lock.didLeaveScreen()
        comeBack()
        #expect(!lock.isCovered)
    }

    @Test func itAsksAtLaunch() async throws {
        app.prefs.lock = true
        defer { app.prefs.lock = false }
        lock.start()
        #expect(lock.state == .locked)
        lock.didComeToFront()
        #expect(try await isOpen())
    }

    @Test func aShortTimeAwayIsOnlyCovered() async throws {
        app.prefs.lock = true
        defer { app.prefs.lock = false }
        app.prefs.autoLockMinutes = 1
        leave()
        #expect(lock.state == .curtain)
        comeBack()
        #expect(lock.state == .open)
    }

    @Test func atOnceMeansAtOnce() async throws {
        app.prefs.lock = true
        app.prefs.autoLockMinutes = 0
        defer { (app.prefs.lock, app.prefs.autoLockMinutes) = (false, 1) }
        lock.willLeaveFront()
        #expect(lock.state == .curtain)
        lock.didLeaveScreen()
        #expect(lock.state == .locked)
        comeBack()
        #expect(try await isOpen())
    }

    @Test func aStrangerStaysOutside() async throws {
        let lock = AppLock { _ in false }
        var isShown = false
        lock.lockNow()
        lock.whenUnlocked { isShown = true }
        lock.unlock()
        try await Task.sleep(for: .milliseconds(500))
        #expect(lock.state == .locked && !lock.isAsking && !isShown)
    }

    @Test func theLastWishIsGrantedOnceItIsOpen() async throws {
        var done: [String] = []
        lock.whenUnlocked { done.append("open") }
        #expect(done == ["open"])
        lock.lockNow()
        lock.whenUnlocked { done.append("first") }
        lock.whenUnlocked { done.append("second") }
        // Locked by hand: it waits for the button.
        lock.didComeToFront()
        try await Task.sleep(for: .milliseconds(300))
        #expect(lock.state == .locked && done == ["open"])
        lock.unlock()
        #expect(try await isOpen())
        #expect(done == ["open", "second"])
    }
}
