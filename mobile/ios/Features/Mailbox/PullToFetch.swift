import Observation
import SwiftUI
import UIKit

/// How far the list has scrolled, for what follows it from outside: the sky, the small title and
/// the envelope. Only those views read it, so the rows are not worked out again while scrolling.
@Observable final class ListScroll {
    /// From the top of the page; negative while it is pulled down. Stops where the sky is out of sight.
    private(set) var offset: CGFloat = 0
    /// The large title is under the bar.
    private(set) var isPastTitle = false
    /// Where the page begins under the bar, and how high its title is with what belongs to it.
    var top: CGFloat = 0
    var titleHeight: CGFloat = 0

    func moved(to offset: CGFloat) {
        let offset = min(offset, 420)
        if offset != self.offset { self.offset = offset }
        let isPast = offset > 38
        if isPast != isPastTitle { isPastTitle = isPast }
    }
}

/// Pulling the list down to fetch mail: an envelope follows the finger, waits on the wind while
/// the mail is fetched, and flies off.
///
/// It listens to the list's own scrolling and never takes part in it: only when the finger lets
/// go below the mark does it keep the page a little lower for as long as the fetching takes.
@Observable final class PullToFetch: NSObject {
    enum Phase { case idle, fetching, leaving }

    /// What to say about the last time, for a few seconds.
    enum Outcome: Equatable {
        case received(Int)
        case nothingNew, offline, failed
    }

    private(set) var phase = Phase.idle
    /// Letting go now fetches.
    private(set) var isArmed = false
    private(set) var outcome: Outcome?
    /// The room the envelope takes above the page while mail is fetched.
    private(set) var held: CGFloat = 0

    /// Fetches, and says how it went.
    @ObservationIgnored var fetch: () async -> Outcome = { .nothingNew }
    @ObservationIgnored private weak var scrollView: UIScrollView?
    @ObservationIgnored private var mover: Mover?
    @ObservationIgnored private var forgetting: Task<Void, Never>?

    static let mark: CGFloat = 78
    private static let room: CGFloat = 72

    /// The offset at which the page is at its top.
    private var top: CGFloat { -(scrollView.map { $0.adjustedContentInset.top - held } ?? 0) }

    func attach(to scrollView: UIScrollView) {
        guard scrollView !== self.scrollView else { return }
        self.scrollView?.panGestureRecognizer.removeTarget(self, action: #selector(panned))
        self.scrollView = scrollView
        scrollView.panGestureRecognizer.addTarget(self, action: #selector(panned))
        // The list was drawn anew while mail is fetched.
        scrollView.contentInset.top += held
    }

    @objc private func panned(_ pan: UIPanGestureRecognizer) {
        guard phase == .idle, let scrollView else { return }
        switch pan.state {
        case .changed:
            let isBelow = top - scrollView.contentOffset.y > Self.mark
            if isBelow != isArmed {
                isArmed = isBelow
                if isBelow { Haptic.tap() }
            }
        case .ended:
            if isArmed { start() }
            isArmed = false
        case .cancelled, .failed:
            isArmed = false
        default:
            break
        }
    }

    /// Fetches without a pull, from the menu.
    func startFromMenu() {
        guard phase == .idle, let scrollView else { return }
        guard scrollView.contentOffset.y > top + 1 else { return start() }
        move(to: top) { self.start() }
    }

    private func start() {
        phase = .fetching
        outcome = nil
        forgetting?.cancel()
        hold(true)
        Task {
            // Even a quick answer lets the envelope be seen.
            async let atLeast: Void? = try? Task.sleep(for: .milliseconds(900))
            let outcome = await fetch()
            _ = await atLeast
            phase = .leaving
            try? await Task.sleep(for: .milliseconds(330))
            self.outcome = outcome
            hold(false)
            phase = .idle
            forgetting = Task {
                try? await Task.sleep(for: .seconds(4))
                if !Task.isCancelled { self.outcome = nil }
            }
        }
    }

    /// Keeps the page lower, or lets it return. The inset only ever changes where the page
    /// already is, so nothing jumps.
    private func hold(_ on: Bool) {
        guard let scrollView else { return }
        if on {
            let from = scrollView.contentOffset
            held = Self.room
            scrollView.contentInset.top += Self.room
            scrollView.setContentOffset(from, animated: false)
            move(to: top - Self.room)
        } else {
            let isAtTop = scrollView.contentOffset.y < top
            let release = {
                self.held = 0
                scrollView.contentInset.top -= Self.room
            }
            if isAtTop, !scrollView.isTracking { move(to: top, then: release) } else { waitForFinger(then: release) }
        }
    }

    private func waitForFinger(then release: @escaping () -> Void) {
        Task {
            while let scrollView, scrollView.isTracking { try? await Task.sleep(for: .milliseconds(60)) }
            guard let scrollView else { return }
            if scrollView.contentOffset.y < top { move(to: top, then: release) } else { release() }
        }
    }

    private func move(to y: CGFloat, then done: @escaping () -> Void = {}) {
        guard let scrollView else { return done() }
        mover?.stop()
        mover = Mover(scrollView, to: y) { [weak self] in
            self?.mover = nil
            done()
        }
    }
}

/// Moves a scroll view on a spring without bounce, frame by frame, and lets go when touched.
private final class Mover: NSObject {
    private weak var scrollView: UIScrollView?
    private let from: CGFloat
    private let to: CGFloat
    private var done: (() -> Void)?
    private var link: CADisplayLink?
    private var began: CFTimeInterval?

    init(_ scrollView: UIScrollView, to: CGFloat, done: @escaping () -> Void) {
        self.scrollView = scrollView
        self.to = to
        self.done = done
        from = scrollView.contentOffset.y
        super.init()
        // Ends whatever the scroll view was still doing by itself.
        scrollView.setContentOffset(scrollView.contentOffset, animated: false)
        link = CADisplayLink(target: self, selector: #selector(step))
        link?.add(to: .main, forMode: .common)
    }

    @objc private func step(_ link: CADisplayLink) {
        guard let scrollView, !scrollView.isTracking else { return finish() }
        let time = link.targetTimestamp - (began ?? link.timestamp)
        if began == nil { began = link.timestamp }
        let rate = 2 * Double.pi / 0.36
        let left = (1 + rate * time) * exp(-rate * time)
        guard left > 0.002 else {
            scrollView.contentOffset.y = to
            return finish()
        }
        scrollView.contentOffset.y = to + (from - to) * left
    }

    private func finish() {
        stop()
        done?()
        done = nil
    }

    func stop() {
        link?.invalidate()
        link = nil
    }
}

/// The envelope above the page.
struct PullEnvelope: View {
    let pull: PullToFetch
    let scroll: ListScroll
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let pulled = max(0, -scroll.offset)
        if pulled > 1 || pull.phase != .idle {
            VStack(spacing: 4) {
                envelope(near: min(pulled / PullToFetch.mark, 1.4))
                Text("松手收信").font(12).foregroundStyle(.ink2).opacity(pull.isArmed ? 1 : 0)
            }
            .frame(maxWidth: .infinity)
            .frame(height: 70)
            .offset(y: pulled - 74)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        }
    }

    @ViewBuilder private func envelope(near: CGFloat) -> some View {
        let isLeaving = pull.phase == .leaving
        let k = pull.phase == .idle ? near : 1
        Envelope(width: 52, drift: pull.phase == .fetching ? .hurrying : .still, paper: Color(0xffffff, 0xdfe9ff))
            .scaleEffect(isLeaving ? 0.7 : 0.6 + 0.4 * min(k, 1))
            .rotationEffect(.degrees(isLeaving ? -16 : pull.phase == .idle ? 14 - 17 * k : 0))
            .offset(
                x: isLeaving ? (reduceMotion ? 0 : 150) : (1 - k) * -26,
                y: isLeaving ? (reduceMotion ? 0 : -70) : (1 - k) * 10
            )
            .opacity(isLeaving ? 0 : pull.phase == .idle ? min(max((k - 0.2) * 1.6, 0), 1) : 1)
            .animation(isLeaving ? .timingCurve(0.5, 0, 0.9, 0.5, duration: 0.36) : nil, value: isLeaving)
    }
}
