import UIKit

/// Where somebody is in a mail. It names a paragraph and not a height, so that it is found again
/// on a page of another width, or on one that was drawn anew.
nonisolated enum MailPlace: Equatable {
    /// A paragraph, and how much of it is above the place: 1 is its end, and more the room below it.
    case text(Int, Double)
    /// In what the app shows above the mail or below it, that many points away.
    case above(CGFloat)
    case below(CGFloat)
}

/// Keeps the reader's place while the page around a mail changes its shape, as when a display is
/// unfolded or turned: the lines in the upper part of what is in view stay there.
final class PlaceKeeper {
    /// How far down in what is in view the eyes are.
    private static let line: CGFloat = 0.25
    /// A conversation is one page with several mails on it.
    private static let all = NSHashTable<PlaceKeeper>.weakObjects()

    private weak var view: MailWebView?
    /// What scrolls the page.
    private weak var scroller: UIScrollView?
    private var lastMove = ContinuousClock.now
    private var rest: Task<Void, Never>?
    /// Set while the page is on its way back to the place: it is not the reader who scrolls.
    private var way: Task<Void, Never>?
    /// Where the page came to rest then. A page with more room cannot always scroll as far, and
    /// the place stays the reader's for the next change.
    private var arrival: CGFloat?

    init(_ view: MailWebView) {
        self.view = view
        Self.all.add(self)
    }

    /// The mail stands on another page now, or on none.
    func follow(_ page: UIScrollView?) {
        // On an iPhone that does not fold, a page never changes its shape.
        scroller = Display.isSlender(page?.window?.windowScene?.screen) ? nil : page
        if scroller == nil { stop() }
    }

    func stop() {
        rest?.cancel()
        way?.cancel()
        (rest, way, arrival) = (nil, nil, nil)
    }

    // MARK: Remembering it

    /// Called with every step the page scrolls.
    func moved() {
        guard let scroller else { return }
        if way != nil {
            guard scroller.isTracking else { return }
            way?.cancel()
            way = nil
        }
        if arrival.map({ abs($0 - scroller.contentOffset.y) > 1 }) == true { arrival = nil }
        lastMove = .now
        guard rest == nil else { return }
        rest = Task { [weak self] in
            while !Task.isCancelled, let self, self.isMoving { try? await Task.sleep(for: .milliseconds(120)) }
            guard !Task.isCancelled else { return }
            self?.rest = nil
            await self?.remember()
        }
    }

    private var isMoving: Bool {
        guard let scroller else { return false }
        return scroller.isTracking || scroller.isDecelerating || lastMove.duration(to: .now) < .milliseconds(120)
    }

    /// The keepers of the mails on this page, from the top down.
    private var onPage: [PlaceKeeper] {
        Self.all.allObjects.filter { $0.scroller != nil && $0.scroller === scroller && $0.view?.mail != nil }.sorted { $0.frame.minY < $1.frame.minY }
    }

    private var frame: CGRect { view.map { $0.convert($0.bounds, to: scroller) } ?? .zero }

    /// One of them does it for all: the place is in the mail it stands in, or else in the next one.
    private func remember() async {
        let keepers = onPage
        guard let scroller, keepers.first === self else { return }
        guard keepers.allSatisfy({ $0.way == nil && $0.arrival == nil && $0.view?.isReady == true }) else { return }
        let offset = scroller.contentOffset.y, insets = scroller.adjustedContentInset
        // At its top a page opens anyway.
        guard offset > 1 - insets.top else { return keepers.forEach { $0.view?.mail?.place = nil } }
        let height = scroller.bounds.height - insets.top - insets.bottom, line = offset + insets.top + height * Self.line
        guard let keeper = keepers.first(where: { $0.frame.maxY > line }) ?? keepers.last, let view = keeper.view else { return }
        let y = line - keeper.frame.minY, end = keeper.frame.height
        let place: MailPlace? = if y < 0 { .above(-y) } else if y > end { .below(y - end) } else { await view.place(at: y) }
        guard scroller.contentOffset.y == offset, way == nil else { return }
        for other in keepers { other.view?.mail?.place = other === keeper ? place : nil }
    }

    // MARK: Going back to it

    /// The page was drawn anew, or has another width.
    func comeBack() {
        guard scroller != nil, let mail = view?.mail, let place = mail.place else { return }
        way?.cancel()
        way = Task { [weak self] in
            await self?.goBack(to: place, in: mail)
            // Else another one took over, or the reader did.
            guard !Task.isCancelled, let self else { return }
            self.way = nil
            // They may have jumped to the top meanwhile.
            self.moved()
        }
    }

    /// The page finds its height bit by bit: the mail is laid out, then its pictures come, and
    /// others above it do the same. A device that is turned changes what is in view of it as well.
    private func goBack(to place: MailPlace, in mail: MailBody) async {
        let end = ContinuousClock.now + .seconds(1.5)
        var shape: Shape?, isBack = false
        while .now < end, !Task.isCancelled, let view, let scroller, !scroller.isTracking {
            let now = Shape(page: scroller.contentSize, seen: scroller.bounds.size, insets: scroller.adjustedContentInset)
            if shape != now, abs(view.bounds.height - mail.height) < 1 {
                shape = now
                let top = await view.top(of: place)
                guard !Task.isCancelled else { return }
                if let top { show(frame.minY + top) }
            }
            if !isBack, shape != nil, onPage.allSatisfy({ $0.view?.isReady == true }) {
                isBack = true
                mail.isBackInPlace()
            }
            try? await Task.sleep(for: .milliseconds(16))
        }
    }

    private struct Shape: Equatable {
        var page: CGSize
        var seen: CGSize
        var insets: UIEdgeInsets
    }

    private func show(_ y: CGFloat) {
        guard let scroller else { return }
        let insets = scroller.adjustedContentInset, height = scroller.bounds.height - insets.top - insets.bottom
        let lowest = max(-insets.top, scroller.contentSize.height + insets.bottom - scroller.bounds.height)
        let offset = min(max(y - insets.top - height * Self.line, -insets.top), lowest)
        arrival = offset
        guard abs(offset - scroller.contentOffset.y) > 1 else { return }
        scroller.setContentOffset(CGPoint(x: scroller.contentOffset.x, y: offset), animated: false)
    }
}
