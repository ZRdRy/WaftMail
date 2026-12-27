import SwiftUI
import Testing
@testable import Waft

/// A display is folded, unfolded or turned while a translated letter is open. Another view draws
/// the letter then, and for a moment there are two. What it says goes on being in the language that
/// the bar above it names.
@MainActor @Suite(.serialized) struct BilingualFoldTests {
    let app = AppModel.shared

    init() async throws {
        try #require(try await comesTrue(within: 20) { if case .ready = app.phase { true } else { false } })
    }

    private func text(_ view: MailWebView?) async -> String { await view?.run("return document.getElementById('mail').innerText") as? String ?? "" }

    private func isInEnglish(_ view: MailWebView?) async -> Bool {
        let text = await text(view)
        return text.contains("Thanks for the draft") && !text.contains("予安")
    }

    private func isInChinese(_ view: MailWebView?) async -> Bool {
        let text = await text(view)
        return text.contains("予安，你好：") && !text.contains("Thanks")
    }

    private func isTranslated(_ translation: MailTranslation) -> Bool {
        if case .translated(let service) = translation.state { !service.isEmpty } else { false }
    }

    private func open(_ view: some View) throws -> UIWindow {
        let window = UIWindow(windowScene: try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first))
        window.rootViewController = UIHostingController(rootView: view.environment(app))
        window.isHidden = false
        return window
    }

    private func close(_ window: UIWindow) {
        window.isHidden = true
        window.rootViewController = nil
    }

    /// What the display is like.
    @Observable final class Shape {
        var width: CGFloat = 400
        /// The page has another place in the app, so all of it is made anew.
        var isStacked = false
    }

    // MARK: In the reader

    private struct Reader: View {
        let shape: Shape
        let conversation: Conversation
        let message: MessageDetail

        var body: some View {
            if shape.isStacked { page.transition(.opacity) } else { page.transition(.opacity) }
        }

        private var page: some View {
            ScrollView {
                MessageView(
                    conversation: conversation, message: message,
                    actions: ReaderActions(leave: { $0() }, perform: { $0() }, find: {}, showSource: { _ in })
                )
                .padding(20)
            }
            .frame(width: shape.width)
        }
    }

    @Test func aTranslatedLetterStaysTranslated() async throws {
        let conversation = Conversation(ThreadRef(id: try #require(await app.sample("spring issue")).id))
        await conversation.load(app)
        let message = try #require(conversation.latest), mail = conversation.body(of: message), translation = conversation.translation(of: message)
        let shape = Shape(), window = try open(Reader(shape: shape, conversation: conversation, message: message))
        defer { close(window) }
        #expect(try await comesTrue(within: 10) { mail.isDrawn && translation.language != nil })
        translation.translate(app)
        #expect(try await comesTrue(within: 10) { isTranslated(translation) })

        for width in [640.0, 400, 520, 640, 400] {
            let before = window.mails
            withAnimation(.easeOut(duration: 0.25)) {
                shape.isStacked.toggle()
                shape.width = width
            }
            // What the reader hears of while both are there.
            mail.resize(mail.height + 40)
            #expect(try await comesTrue(within: 10) { window.mails.count == 1 && window.mails != before })
            #expect(try await comesTrue { await isInChinese(window.mails.first) }, "\(width) wide")
            #expect(isTranslated(translation))
            #expect(try await comesTrue { window.mails.first?.bounds.height == mail.height })
        }

        translation.showOriginal()
        withAnimation(.easeOut(duration: 0.25)) { shape.isStacked.toggle() }
        #expect(try await comesTrue(within: 10) { window.mails.count == 1 && mail.web === window.mails.first && mail.web?.isReady == true })
        #expect(try await comesTrue { await isInEnglish(window.mails.first) })
        #expect(translation.state == .original)
    }

    /// The view that is about to go still hears of changes, after the new one has come.
    @Test func theNewerOfTwoViewsCounts() async throws {
        let thread = try #require(await app.sample("spring issue"))
        let mail = MailBody(try #require(try await app.core.thread(thread.id, spam: false)?.messages.last))
        await mail.load(app)
        let translation = MailTranslation(mail), page = MailPage(), old = try await mail.drawn()
        await translation.look(app)

        // The translation begins just when the next view takes over: it waits for that.
        let new = MailWebView.next()
        new.frame = CGRect(x: 0, y: 0, width: 700, height: 100)
        new.show(page, of: mail)
        old.show(page, of: mail)
        #expect(mail.web === new)
        translation.translate(app)
        new.layoutIfNeeded()
        #expect(try await comesTrue(within: 10) { isTranslated(translation) })
        #expect(await isInChinese(new))

        // Only the height of the new one matters.
        let height = mail.height
        old.frame.size.width = 200
        old.layoutIfNeeded()
        try await Task.sleep(for: .milliseconds(400))
        #expect(mail.height == height && height > 0)
        old.close()
        #expect(mail.web === new)

        // The display is folded back at once: the older one stays after all, and has missed something.
        let next = MailWebView.next()
        next.frame = new.frame
        next.show(page, of: mail)
        #expect(mail.web === next)
        translation.showOriginal()
        translation.translate(app)
        let pages = mail.pages
        next.close()
        new.layoutIfNeeded()
        #expect(mail.web === new)
        #expect(try await comesTrue(within: 10) { mail.pages > pages && isTranslated(translation) })
        // As the message on the page does with every page that is drawn.
        await translation.putBack()
        #expect(await isInChinese(new))
    }

    // MARK: Both languages beside each other

    private struct Both: View {
        let shape: Shape
        let ref: ThreadRef
        let messageId: String

        var body: some View {
            if shape.isStacked { page.transition(.opacity) } else { page.transition(.opacity) }
        }

        private var page: some View { BilingualPage(ref: ref, messageId: messageId).frame(width: shape.width) }
    }

    @Test func bothLanguagesStayOnTheirPages() async throws {
        let ref = ThreadRef(id: try #require(await app.sample("spring issue")).id)
        // The letter is open in the app, below the page with both.
        app.router.push(.thread(ref))
        let conversation = app.router.memory(of: .thread(ref)) { Reading(ref) }.conversation
        #expect(try await comesTrue(within: 10) { conversation.latest.map { conversation.translation(of: $0).language } == "en" })
        let message = try #require(conversation.latest), letter = conversation.body(of: message), translation = conversation.translation(of: message)

        let shape = Shape()
        shape.width = 900
        let window = try open(Both(shape: shape, ref: ref, messageId: message.id))
        defer { close(window) }
        /// The one with the original, and the one with the translation.
        func areInPlace() async -> Bool {
            let pages = window.mails
            guard pages.count == 2, pages.allSatisfy({ $0.isReady }) else { return false }
            let left = await isInEnglish(pages[0]), right = await isInChinese(pages[1])
            return left && right
        }
        #expect(try await comesTrue(within: 10) { isTranslated(translation) })
        #expect(try await comesTrue { await areInPlace() })

        // Folded up, unfolded, in the dark, and all of it made anew.
        for width in [400.0, 900] {
            shape.width = width
            #expect(try await comesTrue { window.mails.allSatisfy { $0.bounds.width < width } })
            #expect(try await comesTrue { await areInPlace() }, "\(width) wide")
        }
        let pages = window.mails
        window.overrideUserInterfaceStyle = .dark
        #expect(try await comesTrue { await pages[0].run("return document.documentElement.classList.contains('dark')") as? Bool == true })
        #expect(try await comesTrue { await areInPlace() }, "In the dark")
        withAnimation(.easeOut(duration: 0.25)) {
            shape.isStacked.toggle()
            shape.width = 640
        }
        #expect(try await comesTrue(within: 10) { window.mails.count == 2 && window.mails.allSatisfy { !pages.contains($0) } })
        #expect(try await comesTrue(within: 10) { await areInPlace() }, "On another page")

        #expect(isTranslated(translation))
        #expect(await isInChinese(letter.web))

        // Another test wants it unread, as it was.
        app.router.path = [.list(.inbox)]
        try await app.core.change([ref.id], .unread)
        app.mailChanged([ref.id])
    }
}

private extension UIView {
    /// The mails in it, from the left to the right.
    var mails: [MailWebView] {
        if let mail = self as? MailWebView { return [mail] }
        return subviews.flatMap(\.mails).sorted { $0.convert($0.bounds, to: nil).minX < $1.convert($1.bounds, to: nil).minX }
    }
}
