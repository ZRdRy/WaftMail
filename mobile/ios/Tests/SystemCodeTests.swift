import Foundation
import Testing
import UIKit
@testable import Waft

/// A login code from its arrival until it was used, in the capsule at the top.
@MainActor @Suite(.serialized) struct SystemCodeTests {
    let app = AppModel.shared
    let codes = SignInCodes()

    init() async throws {
        try #require(await app.isOpened())
        // Behind other apps or the lock screen, a code is not shown but told about.
        await UIApplication.shared.becomesActive()
    }

    /// Lets a letter of the fictional mailbox bring a code, or a link.
    private func arrive(link: String? = nil, in codes: SignInCodes? = nil) async throws -> ThreadSummary {
        let thread = try #require(await app.sample("包裹"))
        try await app.core.change([thread.id], .unread)
        await (codes ?? self.codes).receive(SignInNotch(
            threadId: thread.id, messageId: nil, sender: "流明账号", caption: "", value: link == nil ? "482 913" : "lumen.example",
            payload: link ?? "482913", action: "", done: "", opensLink: link != nil
        ))
        return thread
    }

    @Test func itIsCopiedAndItsLetterIsRead() async throws {
        let thread = try await arrive()
        #expect(codes.isOpen && codes.arrival?.letter?.id == thread.id)
        codes.use()
        #expect(codes.isCopied)
        #expect(UIPasteboard.general.string == "482913")
        #expect(try await comesTrue { try await app.core.thread(thread.id)?.summary.isUnread == false })
        #expect(try await comesTrue { !codes.isOpen })
        try await app.core.change([thread.id], .unread)
    }

    @Test func aTapOpensTheLetter() async throws {
        let thread = try await arrive()
        codes.open()
        #expect(!codes.isOpen)
        #expect(app.router.path == [.list(.inbox), .thread(ThreadRef(id: thread.id))])
        app.router.show([.list(.inbox)])
    }

    @Test func whatWasThereStaysBelowTheLetter() async throws {
        for isWriting in [true, false] {
            let thread = try await arrive()
            if isWriting { app.router.compose(.new()) } else { app.router.present(.flow) }
            let before = app.router.presented.map(\.content)
            codes.open()
            #expect(app.router.pages == [.list(.inbox), .thread(ThreadRef(id: thread.id))])
            #expect(app.router.presented.map(\.content).starts(with: before))
            app.router.show([.list(.inbox)])
        }
    }

    @Test func aNewerOneTakesThePlaceOfTheOneBefore() async throws {
        let thread = try await arrive()
        codes.use()
        _ = try await arrive(link: "https://lumen.example/sign-in")
        #expect(codes.isOpen && !codes.isCopied)
        #expect(codes.arrival?.notch.opensLink == true)
        // It came in the same conversation, which stays unread for it.
        try await Task.sleep(for: .seconds(0.8))
        #expect(try await app.core.thread(thread.id)?.summary.isUnread == true)
        codes.close()
        codes.didClose()
        #expect(codes.arrival == nil)
    }

    /// Lets one arrive while the app is covered, and does something before the cover goes.
    private func arriveCovered(_ meanwhile: (ThreadSummary) -> Void = { _ in }) async throws {
        let codes = SignInCodes.shared, lock = AppLock.shared, wasOn = app.prefs.lock
        app.prefs.lock = true
        defer { app.prefs.lock = wasOn }
        lock.willLeaveFront()
        let thread = try await arrive(in: codes)
        #expect(codes.held != nil && !codes.isOpen)
        meanwhile(thread)
        lock.didComeToFront()
        #expect(codes.held == nil && !lock.isCovered)
    }

    @Test func itComesWhenTheCoverGoes() async throws {
        try await arriveCovered()
        #expect(try await comesTrue { SignInCodes.shared.isOpen })
        SignInCodes.shared.close()
        CodeActivity.end()
    }

    @Test func itIsNotShownOverItsOwnLetter() async throws {
        try await arriveCovered { app.open(thread: $0.id, message: nil, of: $0.accountId) }
        try await Task.sleep(for: .milliseconds(400))
        #expect(!SignInCodes.shared.isOpen)
        app.router.show([.list(.inbox)])
    }

    @Test func itStaysInAConversationThatWasOpenAlready() async throws {
        let codes = SignInCodes.shared
        let thread = try #require(await app.sample("包裹"))
        app.open(thread: thread.id, message: nil, of: thread.accountId)
        // The page marks what it opened as read.
        _ = try await comesTrue(within: 8) { try await app.core.thread(thread.id)?.summary.isUnread == false }
        _ = try await arrive(in: codes)
        app.mailChanged([thread.id])
        try await Task.sleep(for: .milliseconds(400))
        #expect(codes.isOpen)
        // Going to it again closes the capsule.
        app.open(thread: thread.id, message: "another", of: thread.accountId)
        #expect(try await comesTrue { !codes.isOpen })
        app.router.show([.list(.inbox)])
        CodeActivity.end()
    }

    @Test func theCapsuleTakesTouchesWhileItIsThere() async throws {
        let windows = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows)
        let window = try #require(windows.compactMap { $0 as? OverlayWindow }.first)
        let codes = SignInCodes.shared
        // On an iPad it is below the bar, on a phone at the very top.
        func isTouchable() -> Bool {
            stride(from: 0, to: 240, by: 8).contains { window.point(inside: CGPoint(x: window.bounds.midX, y: $0), with: nil) }
        }
        #expect(!isTouchable())

        _ = try await arrive(in: codes)
        #expect(try await comesTrue(isTouchable))
        // Another in its place.
        _ = try await arrive(link: "https://lumen.example/sign-in", in: codes)
        try await Task.sleep(for: .seconds(0.6))
        #expect(isTouchable())
        // Another while it leaves.
        codes.close()
        try await Task.sleep(for: .milliseconds(80))
        #expect(!isTouchable())
        _ = try await arrive(in: codes)
        try await Task.sleep(for: .seconds(1))
        #expect(isTouchable())
        codes.close()
        #expect(try await comesTrue { !isTouchable() && codes.arrival == nil })
        CodeActivity.end()
    }

    @Test func aFingerKeepsIt() async throws {
        _ = try await arrive()
        codes.use()
        codes.touched(true)
        try await Task.sleep(for: .seconds(1.5))
        #expect(codes.isOpen)
        codes.touched(false)
        #expect(try await comesTrue { !codes.isOpen })
    }
}
