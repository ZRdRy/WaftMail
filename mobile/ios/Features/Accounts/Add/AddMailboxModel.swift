import SwiftUI

/// Adding a mailbox: what was filled in, what is known about its servers, and how far the
/// connection has come. What was typed stays until the mailbox is connected.
@Observable final class AddMailboxModel {
    enum Page: Hashable {
        case form, connecting, connected
        /// `isFirst`: there was no mailbox yet when it was opened.
        case backup(isFirst: Bool)
    }

    /// The steps of connecting, in the order they happen.
    enum Step: Int, Comparable {
        case servers, login, folders, receiving, done

        static func < (a: Step, b: Step) -> Bool { a.rawValue < b.rawValue }
    }

    let app: AppModel
    /// The other way in: the mailboxes of another device, from its backup.
    let backup: BackupModel
    /// The pages on top of the list of services. Leaving the connection behind gives it up.
    var path: [Page] = [] { didSet { if !path.contains(.connecting) { attempt?.stop() } } }

    /// What the form asks for. It may be another service than the one that was picked: many
    /// companies have their mail at one of the services on the list.
    private(set) var service = MailService.other
    /// Signing in happens on the service's web page.
    private(set) var signsInOnWeb = false
    var address = AddressDraft()
    var secret = ""
    var servers = ServerDraft()
    var showsServers = false

    private(set) var search = ServerSearch.idle
    private(set) var issue: ConnectionIssue?
    private(set) var step = Step.servers
    /// The mailbox that was just added.
    private(set) var added: Account?

    private(set) var presets: [ProviderPreset] = []
    private var picked: MailService?
    /// The servers as they were found or came with the service, to tell them from what the user wrote.
    @ObservationIgnored private var knownServers = ServerDraft()
    @ObservationIgnored private var searching: Task<Void, Never>?
    @ObservationIgnored private var attempt: Attempt?
    /// Mailboxes on their way out again, which takes until their first sync has ended.
    @ObservationIgnored private var unwanted: Set<String> = []

    /// One go at connecting, which the user can turn away from. The mail code finishes it all the
    /// same, so what comes of it has to be looked at.
    private final class Attempt {
        private(set) var isStopped = false
        private(set) var isOver = false

        func stop() {
            guard !isOver, !isStopped else { return }
            isStopped = true
            WebSignIn.shared.close()
        }

        func end() { isOver = true }
    }

    init(app: AppModel) {
        self.app = app
        backup = BackupModel(app: app)
    }

    func restore() { path = [.backup(isFirst: app.accounts.isEmpty)] }

    var isConnecting: Bool { path.last == .connecting }
    /// A careless swipe would throw away what was typed, or what is on its way.
    var holdsSheet: Bool {
        switch path.last {
        case .connecting: true
        case .form: !address.isEmpty || !secret.isEmpty
        case .backup: backup.work != nil || backup.form.hasInput
        case .connected, nil: false
        }
    }
    /// No service was picked: the address tells where the mailbox is.
    var isOther: Bool { picked?.kind == .customImap }
    /// Zoho keeps its mailboxes in several places, and only their owner knows in which.
    var offersZohoPlans: Bool { service.kind == .zoho && search.result == nil }

    /// The services this build of the mail code knows, in the order they are offered.
    var services: [MailService] {
        presets.isEmpty ? MailService.all : MailService.all.filter { preset(of: $0.kind) != nil }
    }

    func preset(of kind: ProviderKind) -> ProviderPreset? { presets.first { $0.id == kind } }

    /// Whether this build may sign in on the web page of a service.
    func canSignInOnWeb(_ kind: ProviderKind) -> Bool { preset(of: kind)?.oauthConfigured != false }

    func load() async {
        guard presets.isEmpty else { return }
        presets = (try? await app.core.providerPresets()) ?? []
        if service.kind != .customImap { use(service) }
    }

    // MARK: Filling in

    /// Opens the form of a service. What was typed there before is still there.
    func pick(_ service: MailService) {
        if picked?.kind != service.kind || (isOther && signsInOnWeb) {
            picked = service
            address = AddressDraft(domains: service.domains)
            secret = ""
            issue = nil
            startOver()
        }
        path = [.form]
    }

    /// The address has been typed. It says where the mailbox is, whatever service was picked.
    func addressEntered() {
        address.settle()
        if !isOther, let domain = address.mailDomain, let owner = service.betterMatch(for: domain) {
            withAnimation(Motion.standard) {
                picked = owner
                address = AddressDraft(domains: owner.domains, address: address.address)
                use(owner)
            }
        }
        searchServers()
    }

    /// What was found out about another domain does not count for this one.
    func addressChanged() {
        issue = nil
        if let known = search.domain, known != address.mailDomain { withAnimation(Motion.standard) { startOver() } }
    }

    /// Google also takes a password made for this app.
    func signInWithPassword() { signsInOnWeb = false }

    private func startOver() {
        searching?.cancel()
        search = .idle
        if isOther, servers != knownServers { service = .other } else { use(picked ?? .other) }
    }

    private func use(_ service: MailService) {
        let preset = preset(of: service.kind)
        self.service = service
        signsInOnWeb = service.kind == .outlook || preset?.signsInOnWeb == true
        servers = preset.map { ServerDraft($0.servers) } ?? ServerDraft()
        knownServers = servers
        showsServers = false
    }

    /// The servers of another data centre of Zoho; `nil` to fill them in.
    func useZoho(_ plan: ZohoPlan) {
        withAnimation(Motion.standard) {
            servers.imap.host = plan.incoming
            servers.smtp.host = plan.outgoing
            knownServers = servers
            showsServers = plan == .other
        }
    }

    // MARK: Looking for the servers

    /// Starts looking as soon as there is an address, while the password is still being typed.
    func searchServers(again: Bool = false) {
        guard isOther, servers == knownServers, let domain = address.mailDomain, again || search.domain != domain else { return }
        issue = nil
        searching?.cancel()
        if let owner = MailService.owning(domain) {
            withAnimation(Motion.standard) {
                use(owner)
                search = .known(domain: domain, owner.kind)
            }
            return
        }
        withAnimation(Motion.standard) { search = .running(domain: domain) }
        searching = Task {
            let outcome: ServerSearch
            do {
                outcome = .finished(domain: domain, try await app.core.discoverServers(email: address.address))
            } catch {
                outcome = .failed(domain: domain, message: (error as? CoreError)?.message ?? error.localizedDescription)
            }
            if !Task.isCancelled { withAnimation(Motion.standard) { take(outcome) } }
        }
    }

    private func take(_ outcome: ServerSearch) {
        // Whoever has filled in the servers meanwhile knows better.
        guard servers == knownServers else { return search = .idle }
        search = outcome
        if let result = outcome.result {
            if let host = result.provider, host != .outlook { service = .of(host) }
            servers.fill(from: result)
            knownServers = servers
        }
        if shownIssue?.concernsServers == true { showsServers = true }
    }

    /// What connecting ran into, else what the search has to say.
    var shownIssue: ConnectionIssue? {
        var issue = issue ?? search.issue(receivesOnly: servers.isReceiveOnly)
        if issue?.remedy == .signInWithMicrosoft, !canSignInOnWeb(.outlook) { return .noMicrosoft }
        if issue?.remedy == .editServers, showsServers { issue?.remedy = nil }
        return issue
    }

    /// The search found nothing a password should be sent to, and the user has not looked at the
    /// servers: connecting would lead nowhere.
    var isBlocked: Bool { isOther && !showsServers && search.result?.isWorthTrying == false }

    // MARK: Connecting

    /// Goes ahead with what was filled in, or returns the field that still needs something.
    func connect() -> EntryField? {
        addressEntered()
        issue = nil
        guard !signsInOnWeb else { return nil }
        guard !address.isEmpty else { return .address }
        guard address.isComplete else {
            issue = ConnectionIssue(title: "邮箱地址不完整", advice: "要像 name@example.com 这样，写出 @ 后面的部分。")
            return .address
        }
        guard !isBlocked else { return nil }
        guard !service.cleaned(secret).isEmpty else { return .secret }
        if showsServers, let missing = servers.missingField { return missing }
        if let known = mailbox(at: address.address) {
            issue = .alreadyAdded(known, in: app)
            return nil
        }
        let hasSeenServers = showsServers
        start { [self] in try await addWithPassword($0, hasSeenServers: hasSeenServers) } explain: { [self] in
            ConnectionIssue($0, secret: service.secret, isOffline: app.isOffline, isAtHome: HomeNetwork.contains(servers.incoming.host))
        }
        return nil
    }

    /// Signs in on the web page of the service.
    func signInOnWeb(_ kind: ProviderKind? = nil) {
        issue = nil
        let kind = kind ?? service.kind
        start { [self] in try await addOnWeb(kind, $0) } explain: { [self] in ConnectionIssue(webSignIn: $0, isOffline: app.isOffline) }
    }

    /// What the button on the issue does.
    func resolve(_ remedy: ConnectionIssue.Remedy) {
        switch remedy {
        case .receiveOnly:
            withAnimation(Motion.standard) {
                servers.isReceiveOnly = true
                issue = nil
            }
            if !secret.isEmpty { _ = connect() }
        case .signInWithMicrosoft: signInOnWeb(.outlook)
        case .searchAgain: searchServers(again: true)
        case .editServers: withAnimation(Motion.standard) { showsServers = true }
        case .chooseAnother: path = []
        case .renewLogin(let id, _): app.router.present(.fixAccount(id: id))
        case .showMailbox(let id): showInbox(of: id)
        case .openSettings: break
        }
    }

    /// Leaves for the inbox of one mailbox, or of all.
    func showInbox(of accountId: String? = nil) {
        app.scope = accountId
        app.router.show([.list(.inbox)])
    }

    /// Starts over with another mailbox.
    func addAnother() {
        picked = nil
        path = []
    }

    private func start(_ add: @escaping (Attempt) async throws -> Account?, explain: @escaping (any Error) -> ConnectionIssue) {
        let attempt = Attempt()
        self.attempt = attempt
        step = .servers
        path.append(.connecting)
        Task {
            do {
                guard let account = try await add(attempt) else { return goBack(from: attempt, with: nil) }
                if attempt.isStopped { return await discard(account) }
                attempt.end()
                await finish(account)
            } catch let obstacle as Obstacle {
                goBack(from: attempt, with: obstacle.issue)
            } catch {
                goBack(from: attempt, with: explain(error))
            }
        }
    }

    /// Something to settle on the form first. `nil`: the form says it already.
    private struct Obstacle: Error { var issue: ConnectionIssue? }

    private func addWithPassword(_ attempt: Attempt, hasSeenServers: Bool) async throws -> Account? {
        await load()
        if isOther {
            searchServers(again: search.hasFailed)
            await searching?.value
            if let result = search.result, !result.isWorthTrying, !hasSeenServers { throw Obstacle() }
        }
        guard servers.isComplete else {
            showsServers = isOther
            throw Obstacle(issue: isOther ? nil : ConnectionIssue(title: "没有连上", advice: "请再试一次。"))
        }
        await pause()
        if attempt.isStopped { return nil }
        advance(to: .login)
        keepRecentMailOnly()
        return try await app.core.addAccount(AddPasswordAccountRequest(
            provider: service.kind, email: address.address, password: service.cleaned(secret), color: color(for: service.kind),
            serverConfig: servers.config(for: address.address)
        ))
    }

    private func addOnWeb(_ kind: ProviderKind, _ attempt: Attempt) async throws -> Account? {
        advance(to: .login)
        keepRecentMailOnly()
        guard let account = try await WebSignIn.shared.run(kind, color: color(for: kind), in: app) else { return nil }
        // The web page decides which account it is, so only now can it turn out to be here already.
        if let known = mailbox(at: account.email, besides: account.id) {
            await discard(account)
            throw Obstacle(issue: .alreadyAdded(known, in: app))
        }
        return account
    }

    private func finish(_ account: Account) async {
        secret = ""
        advance(to: .folders)
        await app.reload()
        // The first sync has begun by itself. Its first signs are worth waiting for, but not for long.
        await wait(atMost: 6) { [self] in
            app.folders.contains { $0.accountId == account.id } || progress(of: account.id) != nil || hasSynced(account.id)
        }
        advance(to: .receiving)
        await wait(atMost: 3) { [self] in (progress(of: account.id)?.completed ?? 0) > 0 || hasSynced(account.id) }
        advance(to: .done)
        await pause()
        added = app.account(account.id) ?? account
        Haptic.success()
        path.append(.connected)
    }

    private func goBack(from attempt: Attempt, with issue: ConnectionIssue?) {
        guard !attempt.isStopped else { return }
        attempt.end()
        self.issue = issue
        if let shownIssue {
            if shownIssue.concernsServers, isOther { showsServers = true }
            Haptic.warning()
        }
        path = [.form]
    }

    /// The mailbox with this address that is here to stay.
    private func mailbox(at address: String, besides id: String? = nil) -> Account? {
        app.accounts.first { $0.email.caseInsensitiveCompare(address) == .orderedSame && $0.id != id && !unwanted.contains($0.id) }
    }

    /// Takes back a mailbox nobody wants: the user turned away, or has it already.
    private func discard(_ account: Account) async {
        unwanted.insert(account.id)
        try? await app.core.removeAccount(account.id)
        await app.reload()
    }

    private func advance(to step: Step) {
        Haptic.tick()
        withAnimation(.easeOut(duration: 0.3)) { self.step = step }
    }

    private func progress(of id: String) -> SyncProgress? { app.syncStatuses[id]?.progress }

    private func hasSynced(_ id: String) -> Bool { ["idle", "error"].contains(app.syncStatuses[id]?.state) }

    /// Long enough to see a step before the next one.
    private func pause() async { try? await Task.sleep(for: .milliseconds(350)) }

    private func wait(atMost seconds: Double, until isDone: () -> Bool) async {
        await pause()
        let end = ContinuousClock.now + .seconds(seconds)
        while !isDone(), ContinuousClock.now < end { try? await Task.sleep(for: .milliseconds(100)) }
    }

    /// A phone starts with the last three months. How far back it goes can be changed right
    /// after, and holds for every mailbox.
    private func keepRecentMailOnly() {
        if app.accounts.isEmpty, app.settings.syncWindowDays == nil { app.updateSettings { $0.syncWindowDays = 90 } }
    }

    /// The colour of the service, or another one when a mailbox has that already.
    private func color(for kind: ProviderKind) -> String? {
        let taken = Set(app.accounts.map { $0.color.lowercased() })
        let own = preset(of: kind).map { [$0.accentColor] } ?? []
        return (own + ["#2563EB", "#16A34A", "#E5484D", "#D97706", "#7C5CE0", "#0D9488", "#DB2777"])
            .first { !taken.contains($0.lowercased()) } ?? own.first
    }
}

private extension ConnectionIssue {
    static let noMicrosoft = ConnectionIssue(
        title: "这个邮箱要用 Microsoft 账号登录", advice: "这个版本的 Waft 没有开通 Microsoft 登录，暂时加不了它。", remedy: .chooseAnother
    )

    static func alreadyAdded(_ account: Account, in app: AppModel) -> ConnectionIssue {
        let isWeb = account.authMethod == .oauth
        guard account.needsReauth || app.syncStatuses[account.id]?.needsReauth == true else {
            return ConnectionIssue(title: "这个邮箱已经在 Waft 里了", advice: "不用再添加一次，它正在正常收信。", remedy: .showMailbox(accountId: account.id))
        }
        return ConnectionIssue(
            title: "这个邮箱已经在 Waft 里了", advice: isWeb ? "它需要重新登录才能继续收信。" : "它需要更新密码才能继续收信。",
            remedy: .renewLogin(accountId: account.id, onWeb: isWeb)
        )
    }
}

#if DEBUG
extension AddMailboxModel {
    /// States that pass too quickly for a picture, or need a server to get to.
    func show(_ scene: String) {
        switch scene {
        case "add-form": address.text = "yuan"
        case "add-search":
            pick(.other)
            address.text = "yuan@studio.example"
            search = .running(domain: "studio.example")
        case "add-other":
            pick(.other)
            address.text = "yuan@studio.example"
            searchServers()
            showsServers = true
        case "add-signin":
            pick(.of(.outlook))
            guard let page = URL(string: "https://example.com") else { return }
            start { _ in await WebSignIn.shared.rehearse(page) } explain: { ConnectionIssue(webSignIn: $0, isOffline: false) }
        case "conn":
            pick(.of(.gmail))
            step = .folders
            path.append(.connecting)
        case "conn-done":
            pick(.of(.gmail))
            added = app.accounts.first
            path.append(.connected)
        default: break
        }
    }
}
#endif
