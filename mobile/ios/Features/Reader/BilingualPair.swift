import Observation
import SwiftUI

/// A message twice: as it was written, and translated. However much longer one language is than
/// the other, each paragraph stands beside its translation.
@Observable final class BilingualPair {
    let translation: MailTranslation
    let original: MailBody
    let translated: MailBody
    /// Both are drawn, and level with each other.
    private(set) var isReady = false
    /// The page the translation was put on; another one is drawn when the appearance changes.
    @ObservationIgnored private var filled = 0

    init(_ translation: MailTranslation) {
        self.translation = translation
        original = translation.mail.pageBeside()
        translated = translation.mail.pageBeside()
    }

    /// All that moves the paragraphs on either page.
    struct Shape: Equatable {
        var heights: [CGFloat]
        var pages: [Int]
        var changes: Int
    }

    var shape: Shape {
        Shape(heights: [original.height, translated.height], pages: [original.pages, translated.pages], changes: translated.changes)
    }

    /// Puts the translation on its page, as far as it has come, and the paragraphs of both at the
    /// same heights.
    func settle() async {
        guard original.pages > 0, translated.pages > 0 else { return }
        if filled != translated.pages {
            filled = translated.pages
            await translation.show(on: translated)
        }
        // A designed mail stays as it was designed.
        if !original.isSheet, !translated.isSheet {
            let tops = await translated.level(with: await original.tops())
            guard !Task.isCancelled else { return }
            await original.level(with: tops)
        }
        isReady = true
    }
}

/// Where the two pages lie: beside each other with the fold of the display between them, or one in
/// the place of the other where there is no room for both.
nonisolated struct BilingualPlan: Equatable {
    struct Column: Equatable {
        var x: CGFloat
        var width: CGFloat
    }

    /// Longer lines are hard to follow.
    private static let widest: CGFloat = 620
    private static let least: CGFloat = 600

    let original: Column
    let translated: Column
    var isPair: Bool { original != translated }

    init(_ size: CGSize, fold: Fold?) {
        guard size.width >= Self.least else {
            let width = min(size.width - 40, Self.widest)
            original = Column(x: (size.width - width) / 2, width: width)
            translated = original
            return
        }
        let crease = fold.flatMap { $0.isUpright ? $0.frame : nil }
        let middle = crease?.midX ?? size.width / 2, gap = crease.map { $0.width + 32 } ?? (size.width < 900 ? 40 : 56)
        let width = min(min(middle, size.width - middle) - gap / 2 - 24, Self.widest)
        original = Column(x: middle - gap / 2 - width, width: width)
        translated = Column(x: middle + gap / 2, width: width)
    }
}

/// Something of the original and the same of its translation, beginning at the same height.
struct Beside: Layout {
    var plan: BilingualPlan

    private var columns: [BilingualPlan.Column] { [plan.original, plan.translated] }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let heights = zip(subviews, columns).map { view, column in view.sizeThatFits(ProposedViewSize(width: column.width, height: nil)).height }
        return CGSize(width: proposal.width ?? plan.translated.x + plan.translated.width, height: heights.max() ?? 0)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for (view, column) in zip(subviews, columns) {
            view.place(at: CGPoint(x: bounds.minX + column.x, y: bounds.minY), proposal: ProposedViewSize(width: column.width, height: nil))
        }
    }
}
