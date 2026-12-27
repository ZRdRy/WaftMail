import SwiftUI

/// Gives the message to the menus of an iPad and the keys of a keyboard, while nothing is in front of it.
struct ComposeCommands: ViewModifier {
    let model: ComposeModel
    @Environment(AppModel.self) private var app
    @Environment(\.presentedId) private var id

    func body(content: Content) -> some View { content.offers(message, as: \.message) }

    private var message: OpenMessage? {
        guard isInFront else { return nil }
        return OpenMessage(id: ObjectIdentifier(model), canSend: !model[.to].isEmpty && !model.isSending) {
            // The menus may be a moment behind.
            if isInFront { Task { await model.send() } }
        }
    }

    private var isInFront: Bool { model.phase == .ready && model.extra == nil && app.router.presented.last?.id == id }
}
