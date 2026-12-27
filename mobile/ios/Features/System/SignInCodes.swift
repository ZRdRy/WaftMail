import Observation
import SwiftUI

/// The login codes and sign-in links that arrive, from the moment they are shown until they are
/// used. One at a time: a newer one takes the place of the one before.
@Observable final class SignInCodes {
    struct Arrival {
        var notch: SignInNotch
        /// The conversation it came in.
        var letter: ThreadSummary?
        var date = Date.now

        var isFresh: Bool { date.timeIntervalSinceNow > -Clipboard.codeLifetime }
    }

    static let shared = SignInCodes()

    /// What the capsule at the top shows. It stays until the capsule has closed.
    private(set) var arrival: Arrival?
    private(set) var isOpen = false
    private(set) var isCopied = false

    /// Came while the app was locked or not in front.
    @ObservationIgnored private(set) var held: Arrival?
    /// Where the user was when the last one came.
    @ObservationIgnored private var pagesAtArrival: [Route] = []
    @ObservationIgnored private let app = AppModel.shared
    @ObservationIgnored private var timer: Task<Void, Never>?

    func start() {
        app.onEvent { event in
            if case .signIn(let notch) = event { Task { await self.receive(notch) } }
        }
        CopySignInCode.run = { try await self.copyFromActivity($0) }
        #if DEBUG
        if Launch.isDemo { CodeActivity.end() }
        #endif
        // A code has served its purpose once its letter was opened or read, wherever that was.
        Task {
            for await _ in Observations({ (self.app.mailRevision, self.app.router.pages) }) { await self.closeIfDone() }
        }
    }

    // MARK: Arriving

    func receive(_ notch: SignInNotch) async {
        pagesAtArrival = app.router.pages
        let arrival = Arrival(notch: notch, letter: await letter(of: notch))
        if UIApplication.shared.applicationState == .active, !AppLock.shared.isCovered { return show(arrival) }
        held = arrival
        if UIApplication.shared.applicationState == .background { await tellHeld() }
    }

    private func letter(of notch: SignInNotch) async -> ThreadSummary? {
        let inbox = FolderRole.inbox.rawValue
        if let id = notch.threadId {
            return try? await app.core.threads(ThreadQuery(folderRole: inbox, threadIds: [id])).first
        }
        let unread = try? await app.core.threads(ThreadQuery(folderRole: inbox, onlyUnread: true, limit: 20))
        return unread?.first { $0.otpCode == notch.payload }
    }

    /// Shows the one that came meanwhile, now that the mail can be seen again.
    func showHeld() {
        guard let arrival = held, !AppLock.shared.isCovered else { return }
        held = nil
        Task { if arrival.isFresh, await !isDone(arrival.letter?.id) { show(arrival) } }
    }

    /// Tells about the one nobody saw, because the app was locked or not on the screen.
    func tellHeld() async {
        guard let arrival = held, arrival.isFresh, let letter = arrival.letter else { return }
        await MailNotices.shared.post(letter, hasSignInLink: arrival.notch.opensLink)
    }

    private func show(_ arrival: Arrival) {
        held = nil
        self.arrival = arrival
        isCopied = false
        isOpen = true
        Haptic.success()
        announce(arrival.notch)
        close(after: UIAccessibility.isVoiceOverRunning ? 45 : 9)
        CodeActivity.start(arrival)
    }

    private func announce(_ notch: SignInNotch) {
        var value = AttributedString(notch.value)
        if !notch.opensLink { value.accessibilitySpeechSpellsOutCharacters = true }
        let caption = notch.opensLink ? String(localized: "\(notch.sender) 发来登录链接") : String(localized: "\(notch.sender) 发来登录验证码")
        AccessibilityNotification.Announcement(AttributedString(caption + ", ") + value).post()
    }

    // MARK: Using it

    /// The button: copies the code, or opens the link.
    func use() {
        guard let arrival, isOpen, !isCopied else { return }
        if arrival.notch.opensLink {
            if let url = URL(string: arrival.notch.payload) { UIApplication.shared.open(url) }
            close()
        } else {
            Clipboard.put(arrival.notch.payload)
            Haptic.success()
            withAnimation(.easeOut(duration: 0.25)) { isCopied = true }
            close(after: 1.1)
        }
        CodeActivity.end()
        Task {
            // The row in the list changes once the finger is gone from the button above it.
            try? await Task.sleep(for: .milliseconds(600))
            // Another code in the same conversation: that one is still to be read.
            if isOpen, !isCopied, self.arrival?.letter?.id == arrival.letter?.id { return }
            await settle(arrival.letter?.id)
        }
    }

    /// The rest of the capsule: opens the letter, on top of what is there.
    func open() {
        guard let arrival, isOpen else { return }
        // Nothing can be opened above a page of the system, such as the one that waits for this code.
        let isBehind = app.router.isBehind
        if isBehind, !arrival.notch.opensLink { return use() }
        close()
        CodeActivity.end()
        if isBehind {
            app.open(thread: arrival.letter?.id, message: arrival.notch.messageId, of: arrival.letter?.accountId)
        } else if let letter = arrival.letter {
            app.router.visit(.thread(ThreadRef(id: letter.id, messageId: arrival.notch.messageId)))
        } else if !app.router.showsPages || !app.router.isInView(.list(.inbox)) {
            app.router.visit(.list(.inbox))
        }
    }

    /// A tap on it outside the app.
    func openFromActivity() {
        guard let code = CodeActivity.current?.attributes else { return }
        CodeActivity.end()
        close()
        AppLock.shared.whenUnlocked { self.app.open(thread: code.threadId, message: code.messageId, of: code.accountId) }
    }

    /// The button outside the app. iOS keeps apps in the background from the clipboard, so this
    /// comes to the front for it where that is so.
    private func copyFromActivity(_ intent: CopySignInCode) async throws {
        guard let code = CodeActivity.current?.attributes else { return }
        if !Clipboard.put(code.code) {
            AppLock.shared.waitForButton()
            try await intent.continueInForeground(alwaysConfirm: false)
            await UIApplication.shared.becomesActive()
            Clipboard.put(code.code)
            Haptic.success()
            if AppLock.shared.isCovered { AppLock.shared.say("验证码已复制") }
        }
        await CodeActivity.showCopied()
        close()
        if await app.isOpened() { await settle(code.threadId) }
    }

    /// The letter of a code that was used is read, and no longer on the lock screen.
    func settle(_ thread: String?) async {
        forget(thread)
        guard let thread else { return }
        MailNotices.shared.remove([thread])
        try? await app.core.change([thread], .read)
        app.mailChanged([thread])
    }

    /// The code was used outside the app, which then does not show it.
    func forget(_ thread: String?) {
        if held?.letter?.id == thread { held = nil }
    }

    // MARK: Leaving

    func close() {
        timer?.cancel()
        isOpen = false
    }

    private func close(after seconds: Double) {
        timer?.cancel()
        timer = Task {
            try? await Task.sleep(for: .seconds(seconds))
            if !Task.isCancelled { close() }
        }
    }

    /// The capsule has gone back into the island.
    func didClose() {
        if !isOpen { arrival = nil }
    }

    /// While a finger is on it, it stays.
    func touched(_ isTouched: Bool) {
        if isTouched { timer?.cancel() } else if isOpen { close(after: isCopied ? 1.1 : 6) }
    }

    private func closeIfDone() async {
        let threads = [CodeActivity.current?.attributes.threadId, isOpen && !isCopied ? arrival?.letter?.id : nil].compactMap(\.self)
        for thread in Set(threads) {
            guard await isDone(thread) else { continue }
            CodeActivity.end(thread: thread)
            if arrival?.letter?.id == thread, !isCopied { close() }
        }
    }

    /// Whether the letter was read or put away, or the user went to it. In a conversation that was
    /// on the screen already when the code came, a letter counts as read by itself: that says nothing.
    private func isDone(_ thread: String?) async -> Bool {
        guard let thread else { return false }
        let pages = app.router.pages
        let isOnScreen = pages.contains { if case .thread(let ref) = $0 { ref.id == thread } else { false } }
        if isOnScreen { return pages != pagesAtArrival }
        let query = ThreadQuery(folderRole: FolderRole.inbox.rawValue, onlyUnread: true, threadIds: [thread])
        return (try? await app.core.threads(query).isEmpty) == true
    }
}
