import Foundation
import Network
import Observation

/// What every page shares: the mailboxes, the settings, and what the mail code is doing.
///
/// Pages read it from the environment (`@Environment(AppModel.self)`) and load their own mail
/// with `core`, again whenever `mailRevision` changes.
@Observable final class AppModel {
    enum Phase {
        case opening
        case failed(StartupIssue)
        case ready
    }

    static let shared = AppModel()

    let core = CoreClient()
    let prefs = Prefs(store: Launch.defaults)
    let router = Router()
    let toasts = Toasts()
    @ObservationIgnored private(set) lazy var mail = MailActions(app: self)
    @ObservationIgnored private(set) lazy var iCloud = ICloudSync(app: self)

    private(set) var phase = Phase.opening
    private(set) var accounts: [Account] = []
    /// Of every mailbox, hidden ones included.
    private(set) var folders: [Folder] = []
    private(set) var settings = AppSettings.standard
    private(set) var triage = TriageCounts(reply: 0, categories: [:])
    private(set) var openTodos = 0
    private(set) var syncStatuses: [String: SyncStatusPayload] = [:]
    private(set) var isOffline = false
    private(set) var aiEnabled = false

    /// The mailbox the lists show; `nil` shows all of them together.
    var scope: String? { didSet { if scope != oldValue { refreshCounts() } } }

    /// Goes up when mail may have changed: load what you show again.
    private(set) var mailRevision = 0
    private(set) var todosRevision = 0
    /// Goes up when the user asks to lock the app now.
    private(set) var lockRequests = 0

    @ObservationIgnored private var started = false
    /// The conversations of the latest changes, the newest last; `nil` when it may be any.
    @ObservationIgnored private var changes: [Set<String>?] = []
    @ObservationIgnored private var isSavingSettings = false
    @ObservationIgnored private var isSavingOrder = false
    /// Goes up when the mailboxes are put into another order here, and again when that has been saved.
    @ObservationIgnored private var orders = 0
    @ObservationIgnored private var savingTemplates: Task<Void, Never>?
    @ObservationIgnored private var pendingChange: Task<Void, Never>?
    @ObservationIgnored private var pendingThreads: Set<String>? = []
    @ObservationIgnored private var listeners: [(CoreEvent) -> Void] = []
    @ObservationIgnored private let network = NWPathMonitor()

    // MARK: Starting

    func start() async {
        guard !started else { return }
        started = true
        Task { for await event in CoreBridge.shared.events { receive(event) } }
        network.pathUpdateHandler = { path in
            let offline = path.status != .satisfied
            Task { @MainActor in self.isOffline = offline }
        }
        network.start(queue: .global(qos: .utility))
        do {
            try await CoreBridge.shared.start(Launch.coreOptions())
            Task { await iCloud.load() }
            settings = try await core.settings()
            await loadTemplates()
            await reload()
            phase = .ready
        } catch let issue as StartupIssue {
            phase = .failed(issue)
        } catch {
            phase = .failed(StartupIssue(stage: "", detail: error.localizedDescription))
        }
    }

    func lockNow() { lockRequests += 1 }

    #if DEBUG
    /// The state without a network, for a picture of it.
    func goOffline() {
        network.cancel()
        isOffline = true
    }
    #endif

    /// Hears every event of the mail code, for the life of the app.
    func onEvent(_ listener: @escaping (CoreEvent) -> Void) { listeners.append(listener) }

    // MARK: Mailboxes

    func account(_ id: String?) -> Account? { accounts.first { $0.id == id } }

    /// The name the user gave a mailbox, else the one it came with.
    func name(of account: Account) -> String {
        let alias = settings.accountOrganization?[account.id]?.alias ?? ""
        if !alias.isEmpty { return alias }
        return account.displayName.isEmpty ? account.email : account.displayName
    }

    func folder(_ id: String?) -> Folder? { folders.first { $0.id == id } }

    /// The user's own folders and labels that lists show, in order.
    func labels(of accountId: String? = nil) -> [Folder] {
        folders.filter { $0.role == FolderRole.label.rawValue && !$0.isHidden && (accountId == nil || $0.accountId == accountId) }
    }

    /// Unread mail of a mailbox's inbox, or of all of them.
    func unread(in accountId: String?) -> Int {
        accounts.filter { accountId == nil || $0.id == accountId }.reduce(0) { $0 + $1.unreadCount }
    }

    /// Puts the mailboxes into another order: at once on screen, then with the mail.
    func arrangeAccounts(_ ids: [String]) {
        let arranged = accounts.arranged(by: ids)
        guard arranged != accounts else { return }
        accounts = arranged
        orders += 1
        guard !isSavingOrder else { return }
        isSavingOrder = true
        attempt {
            defer {
                self.isSavingOrder = false
                self.orders += 1
                // In the order that is kept now, also if this one could not be.
                Task { await self.loadAccounts() }
            }
            var saved: [String] = []
            // Each save replaces the whole order, so an earlier one must not come last.
            while self.accounts.map(\.id) != saved {
                saved = self.accounts.map(\.id)
                try await self.core.reorderAccounts(saved)
            }
        }
    }

    /// What was asked for before the mailboxes were put into another order here may still come in the
    /// old one. It doesn't bring that back.
    private func loadAccounts() async {
        let asked = orders
        guard let latest = try? await core.accounts() else { return }
        accounts = isSavingOrder || asked != orders ? latest.arranged(by: accounts.map(\.id)) : latest
    }

    /// Everything the pages share, again from the mail code.
    func reload() async {
        let shown = settings
        async let accounts: Void = loadAccounts()
        async let folders = core.folders()
        async let statuses = core.syncStatuses()
        async let ai = core.aiConfig()
        async let saved = core.settings()
        await accounts
        SiteIcons.shared.load(for: self.accounts, from: core)
        if let folders = try? await folders { self.folders = folders }
        if let statuses = try? await statuses { syncStatuses = Dictionary(statuses.map { ($0.accountId, $0) }) { $1 } }
        if let ai = try? await ai { aiEnabled = ai.enabled && ai.hasApiKey }
        if let saved = try? await saved {
            // Another device may have changed any of them. What is being changed here stays, but for the
            // names and groups of the mailboxes, which are kept with the settings and change on their own.
            if settings == shown, !isSavingSettings {
                settings = saved
            } else {
                settings.accountOrganization = saved.accountOrganization
            }
        }
        if let scope, account(scope) == nil { self.scope = nil }
        await reloadCounts()
    }

    private func reloadCounts() async {
        async let counts = core.triageCounts(accountId: scope)
        async let todos = core.todos()
        if let counts = try? await counts { triage = counts }
        if let todos = try? await todos { openTodos = todos.count { !$0.completed } }
    }

    private func refreshCounts() { Task { await reloadCounts() } }

    // MARK: Settings

    /// Changes settings: at once on screen, then with the mail.
    func updateSettings(_ change: (inout AppSettings) -> Void) {
        let before = settings
        change(&settings)
        guard settings != before, !isSavingSettings else { return }
        isSavingSettings = true
        attempt {
            defer { self.isSavingSettings = false }
            var kept = before
            // Each save replaces all the settings, so an earlier one must not come last.
            while self.settings != kept {
                let wanted = self.settings
                do {
                    let saved = try await self.core.saveSettings(wanted)
                    if self.settings == wanted { self.settings = saved }
                    kept = saved
                } catch {
                    self.settings = kept
                    throw error
                }
            }
        }
    }

    /// Reply templates are kept with the mail, as the desktop app does.
    private func loadTemplates() async {
        await readTemplates()
        prefs.saveTemplates = { [unowned self] templates in
            savingTemplates = Task { [core, earlier = savingTemplates] in
                await earlier?.value
                try? await core.setValue(Prefs.Template.key, Prefs.Template.json(templates))
            }
        }
    }

    private func readTemplates() async {
        // What was written here last is part of them.
        await savingTemplates?.value
        let shown = prefs.templates
        guard let json = try? await core.value(Prefs.Template.key), prefs.templates == shown else { return }
        prefs.show(Prefs.Template.list(json: json))
    }

    // MARK: Work

    /// Runs `work` and shows what went wrong, if anything did.
    func attempt(_ work: @escaping () async throws -> Void) {
        Task {
            do { try await work() } catch is CancellationError {} catch { toasts.show(error: error) }
        }
    }

    /// Fetches new mail of the mailbox on screen, or of all. Returns how many messages came.
    @discardableResult func refresh() async throws -> Int {
        let count = try await core.sync(accountId: scope)
        await reload()
        mailChanged()
        return count
    }

    /// Tells the pages to load their mail again now, after a change made here.
    func mailChanged(_ threads: Set<String>? = nil) {
        mailRevision += 1
        changes = changes.suffix(31) + [threads]
        Task {
            await loadAccounts()
            if let folders = try? await core.folders() { self.folders = folders }
            await reloadCounts()
        }
    }

    /// The conversations that changed after `revision`, or `nil` when it may be any. A page is told
    /// once when several changes come close together.
    func changedThreads(since revision: Int) -> Set<String>? {
        let missed = mailRevision - revision
        guard missed <= changes.count else { return nil }
        return changes.suffix(missed).reduce([]) { all, threads in threads.flatMap { all?.union($0) } }
    }

    // MARK: Events

    private func receive(_ event: CoreEvent) {
        switch event {
        case .syncStatus(let status):
            syncStatuses[status.accountId] = status
        case .dataChanged(let change):
            if let threads = change?.threadIds, pendingThreads != nil { pendingThreads?.formUnion(threads) } else { pendingThreads = nil }
            // A sync writes many small changes: gather them, so a list is drawn once.
            if pendingChange == nil {
                pendingChange = Task {
                    try? await Task.sleep(for: .milliseconds(120))
                    let threads = pendingThreads
                    pendingChange = nil
                    pendingThreads = []
                    mailChanged(threads)
                }
            }
        case .todosChanged:
            todosRevision += 1
            refreshCounts()
        case .aiConfigChanged:
            Task { if let ai = try? await core.aiConfig() { aiEnabled = ai.enabled && ai.hasApiKey } }
        case .accountSyncChanged:
            Task { await reload() }
        case .iCloudChanged:
            Task { await iCloud.load() }
        case .templatesChanged:
            Task { await readTemplates() }
        default:
            break
        }
        listeners.forEach { $0(event) }
    }
}

nonisolated extension AppSettings {
    /// The mail code's own defaults, shown until the saved settings are read.
    static let standard = AppSettings(
        language: "", theme: "system", listDensity: "card", shortcutPreset: "modern",
        blockRemoteImages: false, blockTrackers: true, darkenMessages: true, sendDelaySeconds: 10,
        newMailNotifications: true, showNotificationDetails: true, signInNotch: true,
        markReadOnOpen: true, archiveAfterReply: false, confirmBeforeTrash: false, textZoom: 1,
        closeToTray: false, launchAtLogin: false, startMinimized: false, menuBarMode: false,
        autoExtractTodos: false, todoScanHours: 24, todoRules: ""
    )
}
