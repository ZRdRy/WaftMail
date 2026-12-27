import UIKit
import UserNotifications

/// The notifications of new mail that came while the app was not on the screen, and the number
/// on its icon.
final class MailNotices {
    static let shared = MailNotices()

    /// The one notification without details. Another replaces it.
    static let plain = "new-mail"
    /// Mail that could not be sent. It is among the drafts.
    static let unsent = "unsent"

    private let app = AppModel.shared
    private let center = UNUserNotificationCenter.current()
    private let answers = NoticeAnswers()
    private var line: Task<Void, Never>?
    /// The conversations told about, with the date of their latest message: once is enough.
    private var told: [String: Int] = [:]
    /// Nothing to tidy up otherwise. Unknown at launch, so assumed.
    private var hasPosted = true

    /// Before the launch ends, or the answer that launched the app is lost.
    func start() {
        center.delegate = answers
        #if DEBUG
        if Launch.isDemo { center.removeAllDeliveredNotifications() }
        #endif
        center.setNotificationCategories(Set(NoticeKind.allCases.map { kind in
            UNNotificationCategory(
                identifier: kind.rawValue, actions: kind.actions.map(\.button), intentIdentifiers: [],
                hiddenPreviewsBodyPlaceholder: String(localized: "有新邮件")
            )
        }))
        // On the screen, the pages show both.
        app.onEvent { event in
            guard UIApplication.shared.applicationState == .background else { return }
            switch event {
            case .newMail(let mail): Task { await self.postArrivals(certain: mail.thread) }
            case .delivery(let result) where [.failed, .uncertain].contains(result.outcome): Task { await self.postUnsent(result) }
            default: break
            }
        }
        Task {
            for await (isReady, _, _) in Observations({ (self.app.isReady, self.app.mailRevision, self.app.prefs.badge) }) where isReady {
                await self.tidy()
            }
        }
        Task { await askForPermission() }
    }

    // MARK: Posting

    /// Everything in the inbox has been seen: what comes from now on is news.
    func remember() async { await inLine { await Arrivals(core: self.app.core).remember() } }

    /// Tells about the mail that came since the user last looked, and about `certain` in any case.
    func postArrivals(certain: String? = nil) async {
        await inLine { await self.tell(Arrivals(core: self.app.core).take(certain: certain)) }
    }

    func post(_ thread: ThreadSummary, hasSignInLink: Bool = false) async {
        await inLine { await self.tell([thread], hasSignInLink: hasSignInLink) }
    }

    /// One after the other, so that no letter is news twice.
    private func inLine(_ step: @escaping () async -> Void) async {
        let before = line
        let current = Task {
            await before?.value
            await step()
        }
        line = current
        await current.value
    }

    /// Those the user wants to hear about, the most important first and with a sound.
    private func tell(_ threads: [ThreadSummary], hasSignInLink: Bool = false) async {
        var letters: [Letter] = []
        for thread in threads.prefix(20) where told[thread.id] != thread.lastDate {
            guard let detail = try? await app.core.thread(thread.id), var letter = Letter(detail) else { continue }
            letter.hasSignInLink = hasSignInLink
            guard isWanted(letter) else { continue }
            told[thread.id] = thread.lastDate
            letters.append(letter)
        }
        guard let first = letters.firstIndex(where: \.isSignIn) ?? letters.firstIndex(where: \.isPersonal) ?? letters.indices.first else { return }
        letters.insert(letters.remove(at: first), at: 0)
        guard app.settings.showNotificationDetails else { return await postPlain(letters) }
        hasPosted = true
        var hasPictures = true
        for (index, letter) in letters.enumerated() {
            let account = app.account(letter.thread.accountId)
            let canSend = account?.serverConfig.receiveOnly != true
            var notice = letter.notice(sounds: index == 0 || letter.isSignIn, canSend: canSend)
            // iOS may take seconds to get ready for the first picture. The news does not wait for it.
            if hasPictures {
                let signed = await within(.seconds(1)) { [notice] in await letter.signed(notice, to: account?.email ?? "") }
                hasPictures = signed != nil
                notice = signed ?? notice
            }
            await add(notice, id: letter.thread.id)
        }
    }

    private func postPlain(_ letters: [Letter]) async {
        let content = UNMutableNotificationContent()
        content.body = String(localized: "有新邮件")
        content.sound = .default
        if letters.count == 1, let letter = letters.first {
            content.userInfo = NoticeInfo(thread: letter.thread.id, message: letter.message.id, account: letter.thread.accountId).userInfo
        }
        await add(content, id: Self.plain)
    }

    /// Login codes and links have a switch of their own; only a silenced mailbox keeps them quiet.
    func isWanted(_ letter: Letter) -> Bool {
        let scope = app.prefs.notifyScopes[letter.thread.accountId] ?? .all
        if scope == .none { return false }
        if letter.isSignIn, app.settings.signInNotch { return true }
        return app.settings.newMailNotifications && (scope == .all || letter.isSignIn || letter.isPersonal)
    }

    private func postUnsent(_ result: SendResponse) async {
        let content = UNMutableNotificationContent()
        content.title = result.outcome == .failed ? String(localized: "邮件没有发出去") : String(localized: "邮件可能没有发出去")
        content.body = CoreText.localized(result.detail)
        content.sound = .default
        await add(content, id: "\(Self.unsent) \(UUID().uuidString)")
    }

    /// An answer written in a notification that could not even be put in line. Its text is not lost.
    func postLost(_ reply: String, to info: NoticeInfo) async {
        let content = UNMutableNotificationContent()
        content.title = String(localized: "回复没有发出去")
        content.body = reply
        content.sound = .default
        content.userInfo = NoticeInfo(thread: info.thread, message: info.message, account: info.account, reply: reply).userInfo
        await add(content, id: UUID().uuidString)
    }

    private func add(_ content: UNNotificationContent, id: String) async {
        try? await center.add(UNNotificationRequest(identifier: id, content: content, trigger: nil))
    }

    // MARK: Tidying up

    func remove(_ threads: [String]) { center.removeDeliveredNotifications(withIdentifiers: threads) }

    /// Takes away the notifications of mail that was read or moved, here or on another device,
    /// and puts the right number on the icon.
    func tidy() async {
        await updateBadge()
        guard hasPosted else { return }
        let shown = Set(await center.deliveredNotifications().compactMap { note in
            NoticeInfo(note.request.content.userInfo).thread == note.request.identifier ? note.request.identifier : nil
        })
        hasPosted = !shown.isEmpty
        guard !shown.isEmpty else { return }
        let query = ThreadQuery(folderRole: FolderRole.inbox.rawValue, onlyUnread: true, limit: shown.count, threadIds: Array(shown))
        guard let unread = try? await app.core.threads(query) else { return }
        remove(Array(shown.subtracting(unread.map(\.id))))
    }

    private func updateBadge() async {
        guard let count = app.prefs.badge ? try? await app.core.unreadInboxCount() : 0 else { return }
        try? await center.setBadgeCount(count)
    }

    /// The app is on the screen: "new mail" is no news there.
    func didReturn() { remove([Self.plain]) }

    // MARK: Permission

    /// Asks once there is a mailbox to hear from and nothing else on the screen, so that it is
    /// clear what for.
    private func askForPermission() async {
        #if DEBUG
        if Launch.isDemo, Launch.scene != "lockscreen" { return }
        #endif
        let isRightTime = Observations {
            self.app.isReady && self.app.accounts.contains { (self.app.prefs.notifyScopes[$0.id] ?? .all) != Prefs.NotifyScope.none }
                && self.app.router.presented.isEmpty
                && !AppLock.shared.isCovered && (self.app.settings.newMailNotifications || self.app.settings.signInNotch)
        }
        for await isRight in isRightTime where isRight {
            guard await center.notificationSettings().authorizationStatus == .notDetermined else { return }
            try? await Task.sleep(for: .seconds(1.2))
            guard app.router.presented.isEmpty, UIApplication.shared.applicationState == .active else { continue }
            _ = try? await center.requestAuthorization(options: [.alert, .badge, .sound, .providesAppNotificationSettings])
            return await updateBadge()
        }
    }
}
