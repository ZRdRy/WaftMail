import SwiftUI

/// Ready-made parts of a message: templates, the date, the signature, and the original.
extension ComposeModel {
    // MARK: Templates

    /// As many as the settings have room for.
    private static let mostTemplates = 30

    func saveAsTemplate() {
        let text = HTMLText.trimmed(editor.text.plainText)
        guard !text.isEmpty else { return }
        guard app.prefs.templates.count < Self.mostTemplates else {
            return app.toasts.show("已经有 \(Self.mostTemplates) 个模板了，先在设置里删掉不用的", icon: "exclamationmark.circle")
        }
        let subject = HTMLText.trimmed(subject)
        let name = subject.isEmpty ? String(localized: "我的模板 \(app.prefs.templates.count + 1)") : subject
        withAnimation(Motion.standard) { app.prefs.templates.append(Prefs.Template(name: String(name.prefix(24)), text: text)) }
        app.toasts.show("已存为模板")
    }

    /// Fills an empty message, or goes in at the caret: a few words into the line, more than one
    /// line between the lines.
    func insert(_ template: Prefs.Template) {
        let text = RichText(plain: template.text)
        if editor.isBlank { editor.replace(with: text, caret: text.end) } else { editor.insert(text, asLines: text.lines.count > 1) }
        keyboard.closePanel()
    }

    // MARK: Date and signature

    func insertDate() {
        editor.insert(RichText(plain: Date.now.formatted(.dateTime.year().month(.wide).day())))
        keyboard.closePanel()
    }

    /// What the mailbox signs with, whether or not this message is signed.
    var offeredSignature: String { body.signature ?? account?.signature.trimmingCharacters(in: .whitespacesAndNewlines) ?? "" }

    /// Goes to where signatures are written.
    func openSignature() { visit(.settings(.writing)) }

    /// Opens a page of the app over the message or, where there is room, beside it.
    func visit(_ page: Route) {
        guard app.router.showsPages else { return keyboard.goBelow { [app] in app.router.visit(page) } }
        // The keyboard, or a panel in its place, lies across both pages.
        keyboard.hide()
        app.router.visit(page)
    }

    // MARK: The original

    /// The original goes on as text, a line apart from what is written, with an empty line below it.
    func moveOriginalIntoText() {
        guard let original else { return }
        editor.history.willChange(.command, at: 0)
        var text = editor.text
        if text.lines.isEmpty { text.lines = [RichLine()] }
        text.lines += [RichLine()] + original.asText.lines + [RichLine()]
        withAnimation(Motion.standard) {
            self.original = nil
            editor.show(text, caret: nil)
        }
        editor.changed()
    }

    func removeOriginal() {
        guard let removed = original else { return }
        editor.history.willChange(.command, at: 0)
        withAnimation(Motion.standard) { original = nil }
        app.toasts.show("已移除引用", icon: "text.quote") { withAnimation(Motion.standard) { self.original = removed } }
    }

    // MARK: The AI

    /// Opens the row where the writer says what the AI should write.
    func ask() {
        keyboard.forgetPanel()
        withAnimation(Motion.quick) { isAsking = true }
    }
}
