import SwiftUI

/// Puts the mailboxes into the order in which they stand everywhere else.
struct AccountOrderPage: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        SettingsList("邮箱顺序") {
            SettingsSection(footer: explanation, inset: 58) {
                ForEach(app.accounts) { account in
                    Cell(Text(verbatim: app.name(of: account)), detail: Text(verbatim: account.email)) {
                        ProviderIcon(provider: account.provider, email: account.email)
                    } trailing: {}
                    .accessibilityElement(children: .combine)
                    .accessibilityActions { moves(of: account.id) }
                }
                .onMove { from, to in
                    var ids = app.accounts.map(\.id)
                    ids.move(fromOffsets: from, toOffset: to)
                    app.arrangeAccounts(ids)
                }
            }
        }
        // Shows the handles.
        .environment(\.editMode, .constant(.active))
    }

    private var explanation: Text {
        if #available(iOS 27, *) {
            Text("拖动右边的把手来排序，也可以在“邮箱”页按住图标直接拖。列出邮箱的地方都按这个顺序显示。")
        } else {
            Text("拖动右边的把手来排序。列出邮箱的地方都按这个顺序显示。")
        }
    }

    /// Reordering without dragging.
    @ViewBuilder private func moves(of id: String) -> some View {
        let ids = app.accounts.map(\.id)
        let at = ids.firstIndex(of: id) ?? 0
        if at > 0 { Button("上移") { swap(at, at - 1) } }
        if at + 1 < ids.count { Button("下移") { swap(at, at + 1) } }
    }

    private func swap(_ one: Int, _ other: Int) {
        var ids = app.accounts.map(\.id)
        ids.swapAt(one, other)
        withAnimation(Motion.standard) { app.arrangeAccounts(ids) }
    }
}
