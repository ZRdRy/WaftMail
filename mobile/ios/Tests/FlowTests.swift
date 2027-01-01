import SwiftUI
import Testing
@testable import Waft

/// Where everything lies while the inbox is gone through, on each display.
@MainActor struct FlowPlanTests {
    /// The room between the bars of the system, and the fold in it.
    struct Display: CustomTestStringConvertible {
        var testDescription: String
        var size: CGSize
        var fold: Fold?
        var shape: FlowPlan.Shape

        init(_ name: String, _ width: CGFloat, _ height: CGFloat, fold: CGRect? = nil, isBent: Bool = false, is shape: FlowPlan.Shape) {
            testDescription = name
            size = CGSize(width: width, height: height)
            self.fold = fold.map { Fold(frame: $0, isBent: isBent) }
            self.shape = shape
        }
    }

    private static let upright = CGRect(x: 455.5, y: 0, width: 40, height: 635), across = CGRect(x: 0, y: 370, width: 669, height: 40)
    static let displays = [
        Display("iPhone", 402, 778, is: .column), Display("small iPhone", 375, 647, is: .column), Display("large iPhone", 440, 860, is: .column),
        Display("Duo, closed", 381, 635, is: .column), Display("Duo, closed, on its side", 593, 432, is: .side),
        Display("Duo, flat", 867, 635, fold: upright, is: .pages), Display("Duo, a book", 867, 635, fold: upright, isBent: true, is: .pages),
        Display("Duo, upright", 669, 832, fold: across, is: .column), Display("Duo, a laptop", 669, 832, fold: across, isBent: true, is: .laptop),
        Display("iPad", 1376, 988, is: .pages), Display("iPad, upright", 1032, 1332, is: .pages), Display("small iPad, upright", 744, 1089, is: .pages),
        Display("iPad, half", 680, 988, is: .column), Display("iPad, a third", 375, 988, is: .column),
    ]

    private func frames(on display: Display, rows: Int? = nil) -> [FlowPart: CGRect] {
        let plan = FlowPlan(display.size, fold: display.fold)
        return FlowLayout(plan: plan).frames(progress: 30) { _ in plan.shape == .pages ? 150 : plan.shape == .laptop ? 90 : 60 }
    }

    @Test(arguments: displays) func everythingHasItsPlace(on display: Display) throws {
        #expect(FlowPlan(display.size, fold: display.fold).shape == display.shape)
        let frames = frames(on: display), whole = CGRect(origin: .zero, size: display.size)
        for (part, frame) in frames {
            #expect(whole.contains(frame), "\(part): \(frame)")
            for (other, place) in frames where other != part { #expect(!frame.intersects(place), "\(part) and \(other)") }
            if let fold = display.fold, fold.isBent || fold.isUpright { #expect(!frame.intersects(fold.frame), "\(part) lies on the fold") }
        }
        let cards = try #require(frames[.cards])
        #expect(cards.width >= 300 && cards.width <= 600)
        #expect(cards.height >= 240)
        #expect(frames[.next] != nil || display.shape != .pages)
        #expect(frames[.pad] != nil || display.shape != .laptop)
    }

    @Test func aPhoneHasThemWhereTheyAlwaysWere() {
        let frames = frames(on: Self.displays[0])
        #expect(frames[.close] == CGRect(x: 16, y: 2, width: 44, height: 44))
        #expect(frames[.undo] == CGRect(x: 342, y: 2, width: 44, height: 44))
        #expect(frames[.progress] == CGRect(x: 74, y: 9, width: 254, height: 30))
        #expect(frames[.cards] == CGRect(x: 16, y: 66, width: 370, height: 626))
        #expect(frames[.buttons] == CGRect(x: 16, y: 718, width: 370, height: 60))
    }

    @Test func withoutABarTheRowKeepsAwayFromTheEdge() throws {
        for display in Self.displays[3...6] {
            let frames = FlowLayout(plan: FlowPlan(display.size, fold: display.fold, safeTop: 0)).frames(progress: 30) { _ in 60 }
            #expect(try #require(frames[.close]).minY == 14)
            #expect(try #require(frames[.undo]).minY == 14)
            #expect(try #require(frames[.cards]).minY == 78)
        }
    }

    @Test func theTwoPagesOfALargeDisplayStayTogether() throws {
        let frames = frames(on: Self.displays[9])
        let close = try #require(frames[.close]), undo = try #require(frames[.undo])
        #expect(undo.maxX - close.minX == 1100)
        #expect(close.minX + undo.maxX == 1376, "In the middle")
    }

    @Test func atTheEndTheListHasTheWholePage() throws {
        let display = Self.displays[6]
        let over = FlowLayout(plan: FlowPlan(display.size, fold: display.fold), isOver: true).frames(progress: 30) { _ in 150 }
        #expect(try #require(over[.next]).maxY > 600)
    }
}

/// The order of the pile, on the fictional mailbox.
@MainActor @Suite(.serialized) struct FlowOrderTests {
    let app = AppModel.shared

    init() async throws {
        #expect(try await comesTrue(within: 20) { if case .ready = app.phase { true } else { false } })
    }

    @Test func onlyUnreadMailIsGoneThroughUntilMoreIsWanted() async throws {
        let inbox = ThreadQuery(accountId: app.scope, folderRole: FolderRole.inbox.rawValue, limit: 200)
        let all = try await app.core.threads(inbox), unread = all.filter(\.isUnread).map(\.id)
        try #require(!unread.isEmpty && unread.count < all.count)
        let pile = FlowPile(step: 3)
        await pile.update(in: app)
        for _ in 0..<40 where pile.queue.count < pile.remaining { await pile.readOn(in: app) }
        #expect(pile.queue.map(\.id) == unread)
        #expect(pile.remaining == unread.count)
        await pile.update(in: app)
        #expect(pile.queue.map(\.id) == unread, "Nothing read is added when mail comes")
        #expect(pile.hasRead)

        // Read elsewhere, there is nothing to go through, and the rest is offered.
        app.mail.setRead(all.filter(\.isUnread), true, quiet: true)
        #expect(try await comesTrue(within: 10) { try await app.core.threads(inbox).allSatisfy { !$0.isUnread } })
        let empty = FlowPile()
        await empty.update(in: app)
        #expect(empty.isFinished && empty.hasRead && empty.remaining == 0)
        await empty.goOn(in: app)
        #expect(!empty.isFinished && !empty.hasRead)
        #expect(Set(empty.queue.map(\.id)) == Set(all.map(\.id)))
        app.mail.setRead(all.filter(\.isUnread), false, quiet: true)
        #expect(try await comesTrue(within: 10) { try await app.core.threads(inbox).filter(\.isUnread).count == unread.count })
    }

    @Test func aCardThatWasChosenComesToTheTop() async throws {
        let pile = FlowPile(includesRead: true)
        await pile.update(in: app)
        try #require(pile.queue.count > 6)
        let before = pile.queue.map(\.id), count = pile.remaining, card = pile.queue[5]
        pile.bring(card, flies: true, in: app)
        #expect(pile.top === card)
        #expect(pile.queue.map(\.id) == [before[5]] + before[..<5] + before[6...])
        #expect(pile.remaining == count)
        #expect(pile.drawn.map(\.id) == [before[5], before[0], before[1]])
        #expect(card.offset.width == pile.room.width, "From the right, where it was")
        #expect(try await comesTrue { card.offset == .zero })
        #expect(try await comesTrue(within: 10) { card.message != nil }, "It can be read")

        pile.bring(card, flies: true, in: app)
        #expect(card.offset == .zero, "It is there already")
        await pile.update(in: app)
        #expect(pile.top === card, "It stays when mail comes")
        pile.bring(pile.queue[1], flies: false, in: app)
        #expect(pile.queue.prefix(2).map(\.id) == [before[0], before[5]])
        #expect(pile.top?.offset == .zero)
    }

    /// The card that has just gone still has its buttons, and a key may reach those first.
    @Test func whatIsAskedForIsDoneWithTheTopCard() async throws {
        let pile = FlowPile(includesRead: true)
        await pile.update(in: app)
        let gone = try #require(pile.queue.first { $0.thread.title.contains("spring issue") })
        pile.bring(gone, flies: false, in: app)
        try #require(try await comesTrue(within: 10) { gone.translation != nil })
        let translation = try #require(gone.translation)
        /// Asks the mailbox, and shows it to the pile, as its page does after every change.
        func isTrue(of card: FlowCard, _ what: (ThreadSummary) -> Bool) async throws -> Bool {
            let summary = try await app.core.thread(card.id)?.summary
            await pile.update(in: app)
            return summary.map(what) ?? false
        }
        await translation.mail.load(app)
        await translation.look(app)
        try #require(translation.language != nil)
        pile.toggleTranslation(in: app)
        #expect(translation.state != .original)
        pile.toggleTranslation(in: app)
        #expect(translation.state == .original)

        pile.finish(.archive, in: app)
        #expect(try await comesTrue(within: 10) { try await isTrue(of: gone) { !$0.inInbox } })
        let top = try #require(pile.top), message = top.message?.id
        try #require(top !== gone && gone.canBeAnswered(in: app) && top.canBeAnswered(in: app))
        pile.toggleTranslation(in: app)
        #expect(translation.state == .original)
        pile.toggleStar(in: app)
        #expect(top.thread.isStarred && !gone.thread.isStarred)
        #expect(try await comesTrue { try await isTrue(of: top, \.isStarred) })
        pile.toggleStar(in: app)
        #expect(try await comesTrue { try await isTrue(of: top) { !$0.isStarred } })
        pile.answer(in: app)
        #expect(app.router.presented.last?.content == .sheet(.aiReply(threadId: top.id, messageId: message)))
        app.router.dismiss()
        pile.reply(in: app)
        #expect(app.router.presented.last?.content == .sheet(.compose(.reply(threadId: top.id, messageId: message))))
        app.router.dismiss()

        pile.stepBack(in: app)
        #expect(pile.top === gone)
        #expect(try await comesTrue(within: 10) { try await isTrue(of: gone, \.inInbox) })
    }

    /// The letter opened from a card lies on the cards, and has buttons of its own.
    @Test func aCardGoesWithItsLetter() async throws {
        let pile = FlowPile(includesRead: true)
        await pile.update(in: app)
        let card = try #require(pile.top), next = pile.queue[1].id
        app.mail.archive([card.thread], quiet: true)
        #expect(try await comesTrue(within: 10) {
            await pile.update(in: app)
            return pile.top?.id == next
        })
        #expect(card.outcome == .archive && pile.done.map(\.id) == [card.id])
        pile.stepBack(in: app)
        #expect(pile.top === card)
        #expect(try await comesTrue(within: 10) { try await app.core.thread(card.id)?.summary.inInbox == true })
    }

    @Test func anAnswerIsOnlyWrittenWhereOneIsWaitedFor() async throws {
        let pile = FlowPile(includesRead: true)
        await pile.update(in: app)
        pile.bring(try #require(pile.queue.first { !$0.thread.needsReply }), flies: false, in: app)
        let before = app.router.presented
        pile.answer(in: app)
        #expect(app.router.presented == before)
    }

    @Test func theListOfWhatComesNextGoesOn() async throws {
        let pile = FlowPile(step: 3, includesRead: true)
        await pile.update(in: app)
        let some = pile.queue.map(\.id)
        #expect(some.count >= 8 && some.count < pile.remaining)
        for _ in 0..<40 where pile.queue.count < pile.remaining { await pile.readOn(in: app) }
        #expect(pile.queue.count == pile.remaining)
        #expect(Array(pile.queue.map(\.id).prefix(some.count)) == some)
        #expect(Set(pile.queue.map(\.id)).count == pile.queue.count)
    }
}

/// What floats above the pages: the login code at the top and the notes at the bottom.
@MainActor struct FlowFloatingTests {
    private static let book = Fold(frame: CGRect(x: 455.5, y: 0, width: 40, height: 635), isBent: true)
    private static let laptop = Fold(frame: CGRect(x: 0, y: 370, width: 669, height: 40), isBent: true)

    @Test func aPhoneHasTheCodeWhereItAlwaysWas() {
        let island = IslandPlace(safeTop: 62, width: 402, isSlender: true), notch = IslandPlace(safeTop: 47, width: 390, isSlender: true)
        #expect(island.hasIsland && island.top == 14 && island.openWidth == 380)
        #expect(!notch.hasIsland && notch.top == 49 && notch.openWidth == 368)
    }

    @Test func onALargeDisplayTheCodeIsACard() {
        for (safeTop, width) in [(32, 1376), (0, 867), (85, 669), (24, 744)] as [(CGFloat, CGFloat)] {
            let place = IslandPlace(safeTop: safeTop, width: width, isSlender: false)
            #expect(!place.hasIsland && place.openWidth == 400)
            #expect(place.top >= 76, "Below the bar")
        }
        let closed = IslandPlace(safeTop: 0, width: 381, isSlender: false, hasBar: false)
        #expect(closed.openWidth == 359 && closed.top == 10)
    }

    @Test func nothingFloatsOverTheFoldOfABook() {
        #expect(Fold.floor(867, fold: Self.book) == 495.5...867)
        #expect(Fold.floor(867, fold: Fold(frame: Self.book.frame, isBent: false)) == 0...867)
        #expect(Fold.floor(669, fold: Self.laptop) == 0...669)
        #expect(Fold.floor(402, fold: nil) == 0...402)
    }

    @Test func aNoteStandsWhereItCanBeRead() {
        #expect(ToastLayer.rise(from: 722, height: 48) == 0, "As ever")
        #expect(ToastLayer.rise(from: 776, height: 48, fold: Self.laptop) == 0)
        // The keyboard has lifted it onto the fold: it stands above that.
        #expect(ToastLayer.rise(from: 420, height: 48, fold: Self.laptop) == 58)
        #expect(ToastLayer.rise(from: 579, height: 48, room: CGRect(x: 500, y: 2, width: 350, height: 465), fold: Self.book) == 122)
    }
}
