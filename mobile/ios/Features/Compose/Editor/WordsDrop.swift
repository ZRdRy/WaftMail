import SwiftUI
import UIKit

/// Words dropped into the text go where they are dropped; the text's own words move there. Files
/// are left to the page around it, which attaches them: a text view by itself would swallow them.
final class WordsDrop: NSObject {
    private unowned let view: ComposeTextView
    private let caret = UIView()
    /// Where the words are that are being dragged, if they are the text's own.
    private var source: NSRange?
    /// The text was being typed in when they were lifted.
    private var wasTyping = false

    init(_ view: ComposeTextView) {
        self.view = view
        super.init()
        caret.backgroundColor = UIColor(Color.brand)
        caret.layer.cornerRadius = 1
        caret.isHidden = true
        view.addSubview(caret)
        view.addInteraction(UIDropInteraction(delegate: self))
        view.textDragDelegate = self
    }

    private func place(of session: any UIDropSession) -> UITextPosition { view.closestPosition(to: session.location(in: view)) ?? view.endOfDocument }

    private func offset(of place: UITextPosition) -> Int { view.offset(from: view.beginningOfDocument, to: place) }
}

extension WordsDrop: UIDropInteractionDelegate {
    func dropInteraction(_ interaction: UIDropInteraction, canHandle session: any UIDropSession) -> Bool {
        view.isEditable && session.items.allSatisfy(\.itemProvider.isWords)
    }

    func dropInteraction(_ interaction: UIDropInteraction, sessionDidUpdate session: any UIDropSession) -> UIDropProposal {
        let place = place(of: session)
        let stays = source.map { NSLocationInRange(offset(of: place), $0) } ?? false
        var line = view.caretRect(for: place)
        line.size.width = 2
        caret.frame = line
        caret.isHidden = stays
        return UIDropProposal(operation: stays ? .cancel : source == nil ? .copy : .move)
    }

    func dropInteraction(_ interaction: UIDropInteraction, sessionDidExit session: any UIDropSession) { caret.isHidden = true }

    func dropInteraction(_ interaction: UIDropInteraction, sessionDidEnd session: any UIDropSession) { caret.isHidden = true }

    func dropInteraction(_ interaction: UIDropInteraction, performDrop session: any UIDropSession) {
        guard let editor = view.editor else { return }
        let location = offset(of: place(of: session))
        if let source {
            editor.move(source, to: location)
            return self.source = nil
        }
        let arriving = session.items.map { $0.itemProvider.words() }
        Task {
            view.selectedRange = NSRange(location: min(location, view.textStorage.length), length: 0)
            for words in arriving {
                let (plain, html) = await words.value
                editor.put(plain, html: html)
            }
        }
    }

    /// Into the line where the words will stand.
    func dropInteraction(_ interaction: UIDropInteraction, previewForDropping item: UIDragItem, withDefault defaultPreview: UITargetedDragPreview)
        -> UITargetedDragPreview? {
        let target = UIDragPreviewTarget(container: view, center: CGPoint(x: caret.frame.midX, y: caret.frame.midY), transform: .init(scaleX: 0.1, y: 0.1))
        return defaultPreview.retargetedPreview(with: target)
    }
}

extension WordsDrop: UITextDragDelegate {
    func textDraggableView(_ textDraggableView: UIView & UITextDraggable, itemsForDrag dragRequest: any UITextDragRequest) -> [UIDragItem] {
        let range = dragRequest.dragRange
        wasTyping = view.isEditable && view.isFirstResponder
        source = view.isEditable ? NSRange(location: offset(of: range.start), length: view.offset(from: range.start, to: range.end)) : nil
        return dragRequest.suggestedItems
    }

    func textDraggableView(_ textDraggableView: UIView & UITextDraggable, dragSessionDidEnd session: any UIDragSession, with operation: UIDropOperation) {
        let areHere = source == nil || operation == .cancel
        source = nil
        // For the time of a drag the system takes the keyboard from the text, and it can only have
        // it back a moment later. Who drops the words somewhere else goes on there.
        guard wasTyping, areHere else { return }
        Task { [weak view = view] in
            for _ in 0..<10 {
                guard let view, !view.becomeFirstResponder() else { return }
                try? await Task.sleep(for: .milliseconds(50))
            }
        }
    }
}
