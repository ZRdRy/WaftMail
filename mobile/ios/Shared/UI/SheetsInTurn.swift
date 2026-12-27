import SwiftUI

extension View {
    /// Shows `item` as a sheet, or as a cover where `isCover` says so. An item that takes the place
    /// of another waits until that one has left: a sheet that is asked for while one is still on
    /// its way out never comes up.
    ///
    /// `isPageLeaving`: the page all this stands on is on its way out itself. It takes along what is
    /// on it; two that are closed one by one at the same time get in each other's way.
    func sheets<Item: Identifiable, Page: View>(
        _ item: Binding<Item?>, isPageLeaving: Bool = false, isCover: @escaping (Item) -> Bool = { _ in false },
        @ViewBuilder page: @escaping (Item) -> Page
    ) -> some View {
        modifier(SheetsInTurn(item: item, isPageLeaving: isPageLeaving, isCover: isCover, page: page))
    }
}

private struct SheetsInTurn<Item: Identifiable, Page: View>: ViewModifier {
    @Binding var item: Item?
    var isPageLeaving: Bool
    var isCover: (Item) -> Bool
    var page: (Item) -> Page
    /// Whose turn it is. It stays theirs until their sheet has left.
    @State private var current: Item?

    func body(content: Content) -> some View {
        content
            .sheet(item: shown { !isCover($0) }, onDismiss: next, content: page)
            .fullScreenCover(item: shown(isCover), onDismiss: next, content: page)
            .onChange(of: item?.id, initial: true) { if current == nil { next() } }
            // A sheet that was closed before it came up does not say that it has left.
            .task(id: [current?.id, item?.id]) {
                guard current?.id != item?.id, (try? await Task.sleep(for: .seconds(1))) != nil else { return }
                next()
            }
    }

    private func next() { if !isPageLeaving { current = item } }

    private func shown(_ isKind: @escaping (Item) -> Bool) -> Binding<Item?> {
        Binding {
            guard let current, isKind(current) else { return nil }
            return item?.id == current.id ? item : isPageLeaving ? current : nil
        } set: { value in
            if value == nil, let current, isKind(current), item?.id == current.id { item = nil }
        }
    }
}
