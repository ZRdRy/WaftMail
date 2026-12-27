import Testing
import UIKit
@testable import Waft

/// The way back leads to the step that was just left, wherever a page was opened from.
@MainActor struct BackTests {
    private let letter = Route.thread(ThreadRef(id: "a")), other = Route.thread(ThreadRef(id: "b"))
    private let settings = Route.settings(.root), ai = Route.settings(.ai)

    private func wide() -> Router {
        let router = Router()
        (router.isSideBySide, router.writesOnPage, router.asksOnPage) = (true, true, true)
        return router
    }

    // MARK: Over sheets

    @Test func nothingClosesForAPageThatIsLookedAt() {
        for sheet in [SheetRoute.compose(.new()), .aiReply(threadId: "a", messageId: nil), .sentence("words", messageId: "a"), .polish(.formal, draftId: "a")] {
            let router = Router()
            router.push(letter)
            router.present(sheet)
            let before = router.presented
            router.visit(ai)
            #expect(router.presented.map(\.content) == [.sheet(sheet), .sheet(.page(ai))])
            // From there it goes on inside, and one step back at a time.
            router.push(.settings(.aiReply), from: ai)
            router.visit(.settings(.todos))
            #expect(router.presented.count == 2 && router.presented[1].pages == [ai, .settings(.aiReply), .settings(.todos)])
            router.close(.settings(.todos))
            router.close(.settings(.aiReply))
            #expect(router.presented.last?.pages == [ai])
            router.close(ai)
            #expect(router.presented == before && router.path == [.list(.inbox), letter])
        }
    }

    @Test func withNothingInFrontItIsAPageLikeAnyOther() {
        let router = Router()
        router.push(letter)
        router.visit(.todos)
        #expect(router.presented.isEmpty && router.path == [.list(.inbox), letter, .todos])
        router.close(.todos)
        #expect(router.path == [.list(.inbox), letter])
    }

    @Test func aLetterLiesOnTheCards() throws {
        let router = Router()
        router.present(.flow)
        let cards = try #require(router.presented.first?.id)
        router.push(letter)
        #expect(router.presented.map(\.path) == [[letter]] && router.path == [.list(.inbox)])
        #expect(router.isInView(letter, on: cards) && !router.isInView(letter))
        // What is looked up there lies on the letter, and the settings it needs on that.
        router.visit(.todos)
        #expect(!router.isInView(letter, on: cards))
        router.close(.todos)
        router.close(letter)
        #expect(router.presented.map(\.path) == [[]])
    }

    @Test func whatIsAboveIsAskedForEachStack() throws {
        let router = wide()
        router.compose(.new())
        #expect(router.above(nil) == nil && router.showsPages)
        router.present(.releaseNotes)
        #expect(router.above(nil)?.content == .sheet(.releaseNotes) && !router.showsPages)
        let message = try #require(router.writing?.id)
        #expect(router.above(message)?.content == .sheet(.releaseNotes))
        router.dismiss()
        #expect(router.above(message) == nil)
    }

    @Test func theSamePageCanBeOpenTwice() throws {
        final class Known {}
        let router = Router()
        router.push(letter)
        let below = router.memory(of: letter) { Known() }
        router.present(.flow)
        router.push(letter)
        let cards = try #require(router.presented.first?.id), above = router.memory(of: letter) { Known() }
        // Each has what it knows for itself: a letter cannot be drawn in two places.
        #expect(above !== below)
        #expect(router.memory(of: letter, on: cards) { Known() } === above && router.memory(of: letter, on: nil) { Known() } === below)
        // The upper one closes first, and what it knew is forgotten.
        router.close(letter)
        #expect(router.path == [.list(.inbox), letter] && router.presented.first?.path == [])
        #expect(router.memory(of: letter) { Known() } === below)
        router.push(letter)
        #expect(router.memory(of: letter) { Known() } !== above)
    }

    @Test func whatIsGoneClosesEverywhere() {
        let account = Route.settings(.account(id: "a")), router = Router()
        router.path = [.list(.inbox), settings, account]
        router.compose(.new())
        router.visit(account)
        router.closeAll(account)
        #expect(router.path == [.list(.inbox), settings] && router.presented.map(\.content) == [.sheet(.compose(.new()))])
    }

    /// On a phone a panel has the keyboard's place, and leaves with it. Not when a page comes over the message.
    @Test(.enabled { await !Keyboard.floats }) func aPanelIsStillThereAfterwards() {
        let keyboard = Keyboard()
        var isFocused = false
        keyboard.focusEditor = { isFocused = true }
        func keyboardLeaves() {
            NotificationCenter.default.post(name: UIResponder.keyboardWillHideNotification, object: nil, userInfo: [UIResponder.keyboardFrameEndUserInfoKey: CGRect.zero])
        }
        keyboard.open(.ai)
        isFocused = false
        keyboard.goBelow {}
        keyboardLeaves()
        #expect(keyboard.panel == .ai && !isFocused)
        keyboard.comeBack()
        #expect(keyboard.panel == .ai && isFocused)
        keyboardLeaves()
        #expect(keyboard.panel == nil)
        // A message that closed below the page starts afresh.
        keyboard.open(.ai)
        keyboard.goBelow {}
        keyboard.dropPanels()
        #expect(keyboard.panel == nil)
        keyboard.open(.insert)
        keyboardLeaves()
        #expect(keyboard.panel == nil)
    }

    // MARK: Two pages

    @Test func theLetterWaitsBelowTheSettings() {
        let router = wide()
        router.push(letter)
        router.openSettings()
        #expect(router.lists == [.list(.inbox), settings] && router.opened.isEmpty)
        router.push(ai, from: settings)
        #expect(router.opened == [ai])
        // Back on the left: both sides are as they were.
        router.left.removeLast()
        #expect(router.path == [.list(.inbox), letter] && router.opened == [letter])
        // A second time from somewhere inside, the first page of the settings comes up again.
        router.openSettings()
        router.push(ai, from: settings)
        router.openSettings()
        #expect(router.path == [.list(.inbox), letter, settings])
    }

    @Test func theSearchLeadsBackToTheContact() {
        let contacts = Route.settings(.contacts), search = Route.search(query: "zhou"), router = wide()
        router.openSettings()
        router.push(contacts, from: settings)
        router.push(search)
        #expect(router.left.last == search && router.opened == [contacts])
        router.push(letter, from: search)
        router.push(other, from: search)
        #expect(router.opened == [other])
        router.close(search)
        #expect(router.path == [.list(.inbox), settings, contacts])
        #expect(router.list(below: settings) == .list(.inbox))
    }

    @Test func besideAMessageTheSettingsStandOnTheLeft() {
        let router = wide()
        router.push(letter)
        router.compose(.reply(threadId: "a"))
        let writing = router.writing
        router.visit(ai)
        #expect(writing != nil && router.writing == writing && router.left == [.list(.inbox), letter, ai])
        router.left.removeLast()
        #expect(router.writing == writing && router.left == [.list(.inbox), letter])
        // Folded up, the message is a sheet, and they lie on that.
        router.writesOnPage = false
        router.visit(ai)
        #expect(router.presented.map(\.content) == [.sheet(.compose(.reply(threadId: "a"))), .sheet(.page(ai))])
    }
}
