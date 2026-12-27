import SwiftUI
import UniformTypeIdentifiers

/// Files, photos and pictures that are dropped anywhere on the page go with the message.
struct ComposeDrop: ViewModifier {
    var model: ComposeModel
    @State private var isOver = false

    func body(content: Content) -> some View {
        content
            .overlay { if isOver { sign.transition(.opacity) } }
            .onDrop(of: [.data], delegate: Drop(model: model, isOver: $isOver))
    }

    private var sign: some View {
        let shape = RoundedRectangle(cornerRadius: 26, style: .continuous)
        return shape.fill(Color.brand.opacity(0.06))
            .overlay { shape.strokeBorder(Color.brand, lineWidth: 2.5) }
            // High up, where the hand that brings them does not hide it.
            .overlay(alignment: .top) {
                Label("松开添加为附件", systemImage: "paperclip")
                    .font(16, .semibold)
                    .foregroundStyle(.white)
                    .padding(.horizontal, 18)
                    .frame(minHeight: 44)
                    .background(.brand, in: .capsule)
                    .padding(.top, 72)
            }
            .padding(8)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }

    private struct Drop: DropDelegate {
        var model: ComposeModel
        @Binding var isOver: Bool

        /// Words are for the text.
        private func files(_ info: DropInfo) -> [NSItemProvider] { info.itemProviders(for: [.data]).filter { $0.fileType != nil } }

        func validateDrop(info: DropInfo) -> Bool { model.phase == .ready && !files(info).isEmpty }

        func dropEntered(info: DropInfo) {
            Haptic.tick()
            withAnimation(.easeOut(duration: 0.15)) { isOver = true }
        }

        func dropUpdated(info: DropInfo) -> DropProposal? { DropProposal(operation: .copy) }

        func dropExited(info: DropInfo) { withAnimation(.easeOut(duration: 0.2)) { isOver = false } }

        func performDrop(info: DropInfo) -> Bool {
            withAnimation(.easeOut(duration: 0.2)) { isOver = false }
            model.attach(dropped: files(info))
            return true
        }
    }
}
