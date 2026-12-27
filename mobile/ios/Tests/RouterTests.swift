import Testing
@testable import Waft

/// Where pages stand when there is room for two, and what becomes of them when there is not.
@MainActor struct RouterTests {
    private let letter = Route.thread(ThreadRef(id: "a")), other = Route.thread(ThreadRef(id: "b"))

    private func wide() -> Router {
        let router = Router()
        (router.isSideBySide, router.writesOnPage, router.asksOnPage) = (true, true, true)
        return router
    }

    private func ask(_ quote: String, about thread: String = "a") -> SheetRoute { .ask(threadId: thread, messageId: nil, quote: quote) }

    @Test func listsStandOnTheLeftAndWhatWasOpenedOnTheRight() {
        let router = wide()
        router.path = [.list(.inbox), .search(query: "x"), letter]
        #expect(router.left == [.list(.inbox), .search(query: "x")])
        #expect(router.opened == [letter])
        // Another letter from the same list takes its place; leaving the search does not close it.
        router.push(other, from: .search(query: "x"))
        #expect(router.opened == [other])
        router.close(.search(query: "x"))
        #expect(router.path == [.list(.inbox), other])
    }

    @Test func theAIIsAskedBesideTheLetter() {
        let router = wide()
        router.push(letter)
        router.present(ask("one"))
        #expect(router.asking != nil && router.onPage == router.asking)
        #expect(router.left == [.list(.inbox), .ask(threadId: "a", messageId: nil, quote: "one")])
        #expect(router.opened == [letter] && !router.isInView(.list(.inbox)))
        // The next passage takes the place of the first.
        router.present(ask("two"))
        #expect(router.presented.map(\.content) == [.sheet(ask("two"))])
        // Closed up, it is a sheet; opened again, it is the same page.
        let shown = router.presented
        router.asksOnPage = false
        #expect(router.asking == nil && router.presented == shown)
        router.asksOnPage = true
        #expect(router.asking == shown.first)
        router.left = [.list(.inbox), letter]
        #expect(router.asking == shown.first && router.path == [.list(.inbox), letter])
        // The way back leads to the list, and the letter stays.
        router.left.removeLast()
        #expect(router.presented.isEmpty && router.path == [.list(.inbox), letter])
    }

    @Test func aSheetThatBecomesAPageStaysOpen() {
        for sheet in [ask("one"), .compose(.new())] {
            let router = wide()
            router.push(letter)
            (router.writesOnPage, router.asksOnPage) = (false, false)
            router.present(sheet)
            // The display unfolds: the system takes the sheet away.
            (router.writesOnPage, router.asksOnPage) = (true, true)
            router.sheetLeft(at: 0)
            #expect(router.onPage?.content == .sheet(sheet))
            // One on top of it can be swiped away as ever.
            router.present(.releaseNotes)
            router.sheetLeft(at: 1)
            #expect(router.presented.map(\.content) == [.sheet(sheet)])
            (router.writesOnPage, router.asksOnPage) = (false, false)
            router.sheetLeft(at: 0)
            #expect(router.presented.isEmpty)
        }
    }

    @Test func aQuestionGoesWithItsLetter() {
        let router = wide()
        router.push(letter)
        router.reading = "a"
        router.present(ask("one"))
        // While pages are drawn anew, nothing is read for a moment.
        router.reading = nil
        router.reading = "a"
        #expect(router.asking != nil)
        router.reading = "b"
        #expect(router.presented.isEmpty)

        router.present(ask("two", about: "b"))
        router.push(letter)
        #expect(router.presented.isEmpty)

        router.present(ask("three"))
        router.compose(.reply(threadId: "a"))
        #expect(router.asking == nil && router.writing != nil)
    }

    @Test func aSheetKeepsWhatItKnowsUntilItIsClosed() {
        final class Known {}
        let router = wide()
        router.push(letter)
        router.present(ask("one"))
        let known = router.memory(of: ask("one")) { Known() }
        #expect(router.memory(of: ask("one")) { Known() } === known)
        router.dismiss(ask("one"))
        router.present(ask("one"))
        #expect(router.memory(of: ask("one")) { Known() } !== known)
    }
}
