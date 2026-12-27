import SwiftUI

extension View {
    /// Does what somebody would do next, once a scene shows this view.
    func onScene(_ names: String..., perform act: @escaping () -> Void) -> some View {
        #if DEBUG
        task {
            guard names.contains(ReaderScenes.current) else { return }
            try? await Task.sleep(for: .milliseconds(700))
            act()
        }
        #else
        self
        #endif
    }
}

#if DEBUG
/// The states of the reader for pictures and tests.
enum ReaderScenes {
    private static let subjects = [
        "review": "评审的材料", "plan": "Q1 发布计划", "lars": "spring issue", "trans-in-mail": "sign-in", "phish": "24 小时后停用",
        "security": "24 小时后停用", "dispatch": "冷启动", "bill": "12 月账单", "pdf": "评审的材料", "photos": "上周末的照片", "ask": "评审的材料", "find": "Q1 发布计划",
        "place": "冷启动", "bilingual": "sign-in", "bilingual-letter": "spring issue",
    ]

    private(set) static var current = ""

    static func show(_ name: String, in app: AppModel) async -> Bool {
        guard let words = subjects[name] else { return false }
        guard let thread = await app.sample(words) else { return true }
        current = name
        let list = (try? await app.core.threads(ThreadQuery(folderRole: "inbox")))?.map(\.id) ?? []
        let page = Route.thread(ThreadRef(id: thread.id, spam: thread.isSpam, order: list))
        app.router.push(page)
        if name == "place" {
            // Somewhere further down.
            try? await Task.sleep(for: .seconds(2))
            guard case .thread(let ref) = page, let mail = app.router.memory(of: page, { Reading(ref) }).conversation.openBodies.last else { return true }
            _ = await mail.find("边缘缓存野外指南")
            await mail.goTo(0)
        }
        guard name == "security" || name == "ask", let message = try? await app.core.thread(thread.id, spam: thread.isSpam)?.messages.last else { return true }
        try? await Task.sleep(for: .milliseconds(700))
        app.router.present(name == "security" ? .security(message) : .ask(threadId: thread.id, messageId: message.id, quote: message.snippet))
        return true
    }
}
#endif
