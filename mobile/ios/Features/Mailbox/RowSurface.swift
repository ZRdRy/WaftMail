import SwiftUI
import UIKit

/// The ground of a row, under its words. It lights up beneath a finger and opens the mail on a
/// tap; on a long press the mail rises as a card with its menu below. A tap on that card opens
/// the mail too, which SwiftUI's own context menu has no way to do. Beside the mailboxes the row
/// can be dragged there.
struct RowSurface: UIViewRepresentable {
    let row: RowModel
    let page: ListPage
    /// A tap before this point, on the sender's picture, picks the row.
    var pictureEnd: CGFloat = 0
    /// A finger is on the picture.
    @Binding var isOnPicture: Bool

    func makeUIView(context: Context) -> RowSurfaceView { RowSurfaceView() }

    func updateUIView(_ surface: RowSurfaceView, context: Context) {
        surface.row = row
        surface.page = page
        surface.pictureEnd = pictureEnd
        surface.onPicture = { isOnPicture = $0 }
        surface.canDrag = page.canDrag
        if page.menuRow == row.thread.id { surface.openMenu() }
    }
}

final class RowSurfaceView: UIView {
    private enum Part { case row, picture }

    var row: RowModel?
    weak var page: ListPage?
    var pictureEnd: CGFloat = 0
    var onPicture: (Bool) -> Void = { _ in }
    var canDrag: Bool {
        get { drag.isEnabled }
        set { if newValue != drag.isEnabled { drag.isEnabled = newValue } }
    }

    private let light = UIView()
    private lazy var drag = UIDragInteraction(delegate: self)
    private var touched: Part?
    private var isUnderPointer = false
    private weak var opener: MenuOpener?

    init() {
        super.init(frame: .zero)
        light.backgroundColor = UIColor(Color.ink)
        light.alpha = 0
        light.isUserInteractionEnabled = false
        light.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        addSubview(light)
        addInteraction(UIContextMenuInteraction(delegate: self))
        drag.isEnabled = false
        addInteraction(drag)
        addGestureRecognizer(UIHoverGestureRecognizer(target: self, action: #selector(pointerMoved)))
    }

    @available(*, unavailable) required init?(coder: NSCoder) { nil }

    // MARK: A tap

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let touch = touches.first, touched == nil else { return }
        let x = touch.location(in: self).x
        let isOnPicture = (effectiveUserInterfaceLayoutDirection == .rightToLeft ? bounds.width - x : x) < pictureEnd
        let part = isOnPicture && page?.isPicking != true ? Part.picture : .row
        touched = part
        if part == .row { shine(true) } else { onPicture(true) }
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        if let touch = touches.first, !bounds.insetBy(dx: 0, dy: -10).contains(touch.location(in: self)) { letGo() }
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) { letGo() }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let part = touched, let row, let page else { return letGo() }
        if page.isPicking {
            letGo()
            return page.toggle(row.thread.id)
        }
        // It stays lit until the page has slid over it.
        letGo(after: part == .row ? 0.42 : 0)
        if part == .row { page.open(row.thread) } else { page.pick(row.thread.id) }
    }

    private func letGo(after delay: TimeInterval = 0) {
        if touched == .picture { onPicture(false) }
        touched = nil
        shine(false, after: delay)
    }

    private func shine(_ on: Bool, after delay: TimeInterval = 0) {
        UIView.animate(
            withDuration: on ? 0.05 : 0.25, delay: delay, options: [.curveEaseOut, .allowUserInteraction, .beginFromCurrentState]
        ) { self.light.alpha = on ? 0.06 : self.isUnderPointer ? 0.03 : 0 }
    }

    @objc private func pointerMoved(_ pointer: UIHoverGestureRecognizer) {
        let isOver = pointer.state == .began || pointer.state == .changed
        guard isOver != isUnderPointer else { return }
        isUnderPointer = isOver
        if touched == nil { shine(false) }
    }

    // MARK: 更多

    /// Opens the menu at the end of the row, once its 更多 button was tapped and it has slid back.
    func openMenu() {
        guard opener == nil, let page, let row else { return }
        let button = MenuOpener(type: .custom)
        button.frame = CGRect(x: effectiveUserInterfaceLayoutDirection == .rightToLeft ? 8 : bounds.width - 82, y: 0, width: 74, height: bounds.height)
        button.showsMenuAsPrimaryAction = true
        button.preferredMenuElementOrder = .fixed
        button.menu = page.menu(for: row.thread)
        button.onClose = { [weak button] in
            page.menuRow = nil
            button?.removeFromSuperview()
        }
        opener = button
        addSubview(button)
        Task {
            try? await Task.sleep(for: .milliseconds(60))
            button.performPrimaryAction()
            // Should no menu come up, nothing may stay in the way of the row.
            try? await Task.sleep(for: .seconds(1))
            if !button.hasOpened { button.onClose() }
        }
    }

    private final class MenuOpener: UIButton {
        var onClose: () -> Void = {}
        private(set) var hasOpened = false

        override func contextMenuInteraction(
            _ interaction: UIContextMenuInteraction, willDisplayMenuFor configuration: UIContextMenuConfiguration,
            animator: (any UIContextMenuInteractionAnimating)?
        ) {
            super.contextMenuInteraction(interaction, willDisplayMenuFor: configuration, animator: animator)
            hasOpened = true
        }

        override func contextMenuInteraction(
            _ interaction: UIContextMenuInteraction, willEndFor configuration: UIContextMenuConfiguration, animator: (any UIContextMenuInteractionAnimating)?
        ) {
            super.contextMenuInteraction(interaction, willEndFor: configuration, animator: animator)
            if let animator { animator.addCompletion(onClose) } else { onClose() }
        }
    }
}

// MARK: - The card

extension RowSurfaceView: UIContextMenuInteractionDelegate {
    func contextMenuInteraction(_ interaction: UIContextMenuInteraction, configurationForMenuAtLocation location: CGPoint) -> UIContextMenuConfiguration? {
        guard let row, let page, !page.isPicking else { return nil }
        // Read while the row is still being pressed, so the card has its words when it rises.
        let words = PeekWords(of: row, core: page.app.core)
        let style = traitCollection.userInterfaceStyle
        return UIContextMenuConfiguration(identifier: nil) {
            let card = UIHostingController(rootView: MailPeek(row: row, words: words, width: page.width - 32).environment(page.app))
            card.sizingOptions = .preferredContentSize
            card.view.backgroundColor = UIColor(Color.raised)
            card.overrideUserInterfaceStyle = style
            return card
        } actionProvider: { _ in
            page.menu(for: row.thread)
        }
    }

    func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction, configuration: UIContextMenuConfiguration, highlightPreviewForItemWithIdentifier identifier: any NSCopying
    ) -> UITargetedPreview? { lifted }

    func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction, configuration: UIContextMenuConfiguration, dismissalPreviewForItemWithIdentifier identifier: any NSCopying
    ) -> UITargetedPreview? { lifted }

    func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction, willPerformPreviewActionForMenuWith configuration: UIContextMenuConfiguration,
        animator: any UIContextMenuInteractionCommitAnimating
    ) {
        guard let row, let page else { return }
        if page.role == .drafts {
            animator.addCompletion { page.open(row.thread) }
        } else {
            // The card grows into the page, which is already there below it.
            animator.preferredCommitStyle = .pop
            animator.addAnimations {
                var still = Transaction()
                still.disablesAnimations = true
                withTransaction(still) { page.open(row.thread) }
            }
        }
    }

    /// The whole row, which is the cell of the list this surface is in.
    private var lifted: UITargetedDragPreview? {
        var view = superview
        while let current = view, !(current is UICollectionViewCell) { view = current.superview }
        guard let cell = view, cell.window != nil else { return nil }
        let look = UIDragPreviewParameters()
        look.backgroundColor = UIColor(Color.paper)
        // The cell itself may reach under the column beside it.
        let own = convert(bounds, to: cell), area = CGRect(x: own.minX, y: cell.bounds.minY, width: own.width, height: cell.bounds.height)
        look.visiblePath = UIBezierPath(roundedRect: area.insetBy(dx: 8, dy: 2), cornerRadius: 20)
        return UITargetedDragPreview(view: cell, parameters: look)
    }
}

// MARK: - Dragging

extension RowSurfaceView: UIDragInteractionDelegate {
    func dragInteraction(_ interaction: UIDragInteraction, itemsForBeginning session: any UIDragSession) -> [UIDragItem] {
        guard let row, let page else { return [] }
        let card = DragCard.picture(of: row, in: traitCollection)
        return page.dragged(with: row.thread).map { thread in
            let item = MailDrag.item(for: thread)
            if thread.id == row.thread.id { item.previewProvider = { card } }
            return item
        }
    }

    /// Only of the row under the finger; the system says how many come along.
    func dragInteraction(_ interaction: UIDragInteraction, previewForLifting item: UIDragItem, session: any UIDragSession) -> UITargetedDragPreview? {
        item.localObject as? String == row?.thread.id ? lifted : nil
    }

    func dragInteraction(_ interaction: UIDragInteraction, previewForCancelling item: UIDragItem, withDefault defaultPreview: UITargetedDragPreview)
        -> UITargetedDragPreview? { item.localObject as? String == row?.thread.id ? defaultPreview : nil }

    func dragInteraction(_ interaction: UIDragInteraction, sessionWillBegin session: any UIDragSession) {
        guard let row, let page else { return }
        MailDrag.shared.begin(page.dragged(with: row.thread), from: page)
    }

    func dragInteraction(_ interaction: UIDragInteraction, session: any UIDragSession, didEndWith operation: UIDropOperation) { MailDrag.shared.end() }

    /// Mail is moved here, and nowhere else.
    func dragInteraction(_ interaction: UIDragInteraction, sessionIsRestrictedToDraggingApplication session: any UIDragSession) -> Bool { true }
}
