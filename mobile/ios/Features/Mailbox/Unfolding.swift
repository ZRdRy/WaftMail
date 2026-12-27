import SwiftUI

/// A part of a list's header that opens and closes. With an animation its height changes step
/// by step, so that the mail below glides to its new place instead of jumping there.
struct Unfolding<Content: View>: View {
    var isOpen: Bool
    /// The height that is left when it is closed.
    var closed: CGFloat = 0
    @ViewBuilder var content: Content

    var body: some View {
        PartOfHeight(open: isOpen ? 1 : 0, closed: closed) { content }
            .clipped()
            .opacity(isOpen ? 1 : 0)
            .allowsHitTesting(isOpen)
            .accessibilityHidden(!isOpen)
    }
}

/// Takes as much of its content's height as is open.
private nonisolated struct PartOfHeight: Layout {
    /// From 0 to 1.
    var open: CGFloat
    var closed: CGFloat

    var animatableData: CGFloat {
        get { open }
        set { open = newValue }
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let size = subviews.first?.sizeThatFits(ProposedViewSize(width: proposal.width, height: nil)) ?? .zero
        return CGSize(width: proposal.width ?? size.width, height: closed + (size.height - closed) * open)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(width: bounds.width, height: nil))
    }
}
