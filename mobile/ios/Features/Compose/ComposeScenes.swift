#if DEBUG
import SwiftUI

/// The states of writing a message, for pictures and tests.
enum ComposeScenes {
    static func show(_ name: String, in app: AppModel) async -> Bool {
        useKeyboardOnScreen()
        app.prefs.defaultFrom = app.accounts.first { $0.email.hasSuffix("@studio.example") }?.id
        switch name {
        case "compose":
            app.router.compose(.new())
        case "reply":
            guard let thread = await app.sample("评审的材料") else { return true }
            app.router.push(.thread(ThreadRef(id: thread.id)), from: .list(.inbox))
            try? await Task.sleep(for: .seconds(1))
            app.router.compose(.reply(threadId: thread.id))
        case "tool-fmt", "tool-att", "tool-ai", "tool-ins":
            let panel: Keyboard.Panel = switch name {
            case "tool-fmt": .format
            case "tool-att": .attachments
            case "tool-ai": .ai
            default: .insert
            }
            addTemplates(to: app)
            let model = await write(to: "suli@studio.example", "周三的访谈", "苏黎：\n访谈的三个问题先发你，方便时看看。", in: app)
            model?.keyboard.open(panel)
        case "ai", "draft":
            guard let thread = await app.sample("评审的材料") else { return true }
            if name == "ai" {
                app.router.present(.aiReply(threadId: thread.id, messageId: nil))
            } else {
                let settings = AiReplySettings.standard
                app.router.compose(.aiReply(threadId: thread.id, intent: settings.quickReplies[0], tone: settings.tones[0]))
            }
        case "check":
            let model = await write(to: "chenhe@qichaun.example", "访谈结论", "陈禾：\n\n访谈结论整理好了，见附件。", in: app)
            await model?.send()
        case "undo":
            let model = await write(to: "chenhe@qichuan.example", "访谈结论", "陈禾：\n访谈结论整理好了，周五见。", in: app)
            await model?.send()
        case "dock":
            await write(to: "suli@studio.example", "周三的访谈", "苏黎：", in: app)
            app.router.dismiss()
        default:
            return false
        }
        return true
    }

    /// Opens the page and writes, as somebody would.
    @discardableResult
    private static func write(to address: String, _ subject: String, _ text: String, in app: AppModel) async -> ComposeModel? {
        app.router.compose(.new(to: [address]))
        // On a busy computer the page takes a while; what is written before it is ready would be lost.
        for _ in 0 ..< 100 where ComposeDesk.shared.current?.phase != .ready { try? await Task.sleep(for: .milliseconds(100)) }
        try? await Task.sleep(for: .milliseconds(500))
        guard let model = ComposeDesk.shared.current else { return nil }
        model.subject = subject
        let text = RichText(plain: text)
        model.editor.replace(with: text, caret: text.end)
        try? await Task.sleep(for: .milliseconds(700))
        return model
    }

    /// The simulator hides the keyboard while it uses the one of the computer.
    private static func useKeyboardOnScreen() {
        let layout = NSSelectorFromString("setHardwareLayout:")
        for mode in UITextInputMode.activeInputModes where mode.responds(to: layout) { mode.perform(layout, with: nil) }
    }

    private static func addTemplates(to app: AppModel) {
        app.prefs.templates = [
            Prefs.Template(name: "跟进提醒", text: "你好：\n\n想跟进一下上次说的那件事，不知道有没有新的进展？\n\n方便时回复我即可。"),
            Prefs.Template(name: "会议邀请", text: "各位好：\n\n想约一个 30 分钟的会，议题是：\n\n时间：\n地点："),
            Prefs.Template(name: "感谢回复", text: "你好：\n\n谢谢你这么快回复，信息很完整，我这边先推进。"),
        ]
    }
}
#endif
