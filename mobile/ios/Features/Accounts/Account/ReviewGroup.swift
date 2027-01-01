import SwiftUI

/// Changes the mail server did not take, or whose outcome nobody knows because the connection broke.
/// The mail code has put them aside: only the user can say what becomes of them.
struct ReviewGroup: View {
    var account: Account
    @Environment(AppModel.self) private var app
    @State private var items: [SyncReviewItem] = []

    var body: some View {
        // A stack is there even with nothing in it; an empty group would never ask for the operations.
        VStack(spacing: 0) {
            if !items.isEmpty {
                CellGroup(Text("待核对的操作"), footer: Text("这些操作没有完成。点一下，决定怎么处理。")) {
                    ForEach(items) { item in
                        Button { ask(about: item) } label: {
                            Cell(Text(verbatim: item.title), detail: Text(CoreText.localized(item.reason))) { CellValue() }
                        }
                        .buttonStyle(.cell)
                    }
                }
                .transition(.opacity)
            }
        }
        .animation(Motion.standard, value: items)
        .task(id: Cause(revision: app.mailRevision, needsReview: app.syncStatuses[account.id]?.needsReview == true)) { await load() }
    }

    private struct Cause: Hashable {
        var revision: Int
        var needsReview: Bool
    }

    private func load() async {
        #if DEBUG
        // The fictional mailbox never loses its connection.
        if Launch.scene == "acctset-review" { return items = SyncReviewItem.samples(account.id) }
        #endif
        if let all = try? await app.core.reviewItems() { items = all.filter { $0.accountId == account.id } }
    }

    private func ask(about item: SyncReviewItem) {
        let keepServer: () -> Void = {
            settle(item, "已按服务器状态更新", icon: "arrow.clockwise") { try await app.core.dismissReviewItem(item.id) }
        }
        let reason = CoreText.localized(item.reason)
        if item.retryable {
            app.toasts.ask(Question(
                title: "这个操作没有完成", text: "\(reason)\n可以再提交一次，或者放下它，以服务器上的状态为准。", confirm: "重新提交",
                other: (title: "以服务器为准", run: keepServer)
            ) { settle(item, "已重新提交") { try await app.core.retryReviewItem(item.id) } })
        } else {
            app.toasts.ask(Question(
                title: "这个操作没有完成", text: "\(reason)\n放下它以后，邮件会按服务器上的状态显示。", confirm: "以服务器为准", run: keepServer
            ))
        }
    }

    private func settle(
        _ item: SyncReviewItem, _ note: LocalizedStringResource, icon: String = "checkmark", _ work: @escaping () async throws -> Void
    ) {
        items.removeAll { $0.id == item.id }
        app.attempt {
            do {
                try await work()
            } catch {
                await load()
                throw error
            }
            app.toasts.show(note, icon: icon)
            _ = try? await app.core.sync(accountId: account.id)
            await app.reload()
            await load()
        }
    }
}

private extension SyncReviewItem {
    var title: String {
        "\(String(localized: actionName)) · \(subject.orNoSubject)"
    }

    var actionName: LocalizedStringResource {
        switch action {
        case "read": "设为已读"
        case "unread": "设为未读"
        case "star": "加星标"
        case "unstar": "取消星标"
        case "answered": "标为已回复"
        case "saveSentCopy": "保存发件副本"
        case "archive": "归档"
        case "unarchive": "取消归档"
        case "notSpam": "不是垃圾邮件"
        case "trash": "移至废纸篓"
        case "spam": "标为垃圾邮件"
        case "move": "移动"
        default: "邮件操作"
        }
    }
}

#if DEBUG
private extension SyncReviewItem {
    static func samples(_ accountId: String) -> [SyncReviewItem] {
        [
            SyncReviewItem(
                id: "move", accountId: accountId, subject: "七月的读书会改到周六", action: "archive",
                reason: "移动结果未核实。请先检查原文件夹和目标文件夹，再处理这条操作。", retryable: false
            ),
            SyncReviewItem(
                id: "star", accountId: accountId, subject: "", action: "star", reason: "邮件标记多次提交失败：远端操作超时", retryable: true
            ),
        ]
    }
}
#endif
