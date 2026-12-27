import SwiftUI

/// Keeping the mailboxes' set-up on a WebDAV drive: connecting to it, deciding what changes, and
/// what is known of the last sync. The mail code encrypts, reads and writes the file.
@Observable final class BackupModel {
    enum Work { case connecting, applying, syncing, disconnecting }

    /// What syncing would change, with the versions chosen where two devices disagree. The mail
    /// code waits for the decision until it is told one way or the other.
    struct Plan: Identifiable {
        var preview: WebDavPreview
        /// The first sync with this folder.
        var isFirst: Bool
        var choices: [String: WebDavChoice] = [:]

        var id: String { preview.token }
        var conflicts: [WebDavPreviewItem] { items(.conflict) }
        var undecided: Int { conflicts.count { choices[$0.id] == nil } }

        func items(_ action: WebDavAction) -> [WebDavPreviewItem] { preview.items.filter { $0.action == action } }
    }

    let app: AppModel
    /// `nil` until it is known.
    private(set) var status: WebDavStatus?
    private(set) var passwords: WebDavCredentialStatus?
    private(set) var work: Work?
    let job = SheetJob()
    /// What went wrong with the backup of the logins, once its sheet has closed.
    var loginIssue: ConnectionIssue?

    var form = WebDavForm()
    /// The certificate a device at home made for itself, for the user to look at.
    var certificate: WebDavCertificate?
    var plan: Plan? {
        didSet { if let old = oldValue, old.id != plan?.id { Task { [core = app.core] in try? await core.cancelWebDav(token: old.id) } } }
    }
    /// The address that was filled in when the user trusted a certificate, and its fingerprint.
    @ObservationIgnored private var trusted: (address: String, fingerprint: String)?

    init(app: AppModel) { self.app = app }

    var isConnected: Bool { status?.url != nil }

    /// Mailboxes that came without their password.
    var waiting: [Account] { app.accounts.filter { $0.needsReauth || app.syncStatuses[$0.id]?.needsReauth == true } }

    func load() async {
        async let status = app.core.webDavStatus()
        async let passwords = app.core.webDavPasswords()
        if let status = try? await status { self.status = status }
        if let passwords = try? await passwords { self.passwords = passwords }
    }

    /// Asks the drive what is there, or returns the field that still needs something.
    /// `isRestoring`: there has to be something to get back.
    func connect(isRestoring: Bool) -> EntryField? {
        job.issue = nil
        if let missing = form.missingField {
            if missing == .passphrase, !form.passphrase.isEmpty {
                job.issue = form.passphrase == form.password
                    ? ConnectionIssue(title: "换一个同步密码", advice: "它不能和网盘的密码一样，否则能进网盘的人也能解开备份。")
                    : ConnectionIssue(title: "同步密码太短", advice: "至少要 12 个字符。")
            }
            return missing
        }
        run(.connecting) { [self] in
            let trust = trusted.flatMap { $0.address == form.address ? $0.fingerprint : nil }
            do {
                let preview = try await app.core.previewWebDav(form.setup(trusting: trust))
                plan = Plan(preview: preview, isFirst: true)
                if isRestoring, preview.items.isEmpty {
                    plan = nil
                    job.issue = ConnectionIssue(title: "这里还没有备份", advice: "这个文件夹里没有 Waft 的备份。核对一下地址，或者先在另一台设备上打开同步。")
                }
            } catch let error as CoreError where trust == nil && error.message.contains("自己签发的证书，需要确认") {
                certificate = try await app.core.webDavCertificate(url: form.address)
            }
        }
        return nil
    }

    /// From now on, only this certificate is accepted at the address that is filled in.
    func trust(_ certificate: WebDavCertificate, isRestoring: Bool) {
        trusted = (form.address, certificate.fingerprint)
        self.certificate = nil
        _ = connect(isRestoring: isRestoring)
    }

    func apply(_ plan: Plan) {
        run(.applying) { [self] in
            defer { self.plan = nil }
            try await app.core.confirmWebDav(token: plan.id, choices: plan.choices)
            form = WebDavForm()
            await load()
            await app.reload()
            announce()
        }
    }

    func syncNow() {
        run(.syncing) { [self] in
            if let preview = try await app.core.syncWebDav() {
                plan = Plan(preview: preview, isFirst: false)
            } else {
                await load()
                announce()
            }
        }
    }

    func disconnect() {
        run(.disconnecting) { [self] in
            try await app.core.disconnectWebDav()
            await load()
        }
    }

    /// Puts what went wrong with the drive into plain words.
    func explain(_ error: any Error) -> ConnectionIssue {
        ConnectionIssue(webDav: error, at: status?.url ?? form.address, isConnected: isConnected, isOffline: app.isOffline)
    }

    private func announce() { app.toasts.show("已同步 \(status?.accountCount ?? 0) 个邮箱", icon: "arrow.triangle.2.circlepath") }

    private func run(_ work: Work, _ steps: @escaping () async throws -> Void) {
        guard !job.isRunning else { return }
        self.work = work
        // A permission or a password may have to be looked up elsewhere meanwhile.
        let time = BackgroundTime("WebDAV")
        job.run { [self] in
            defer {
                self.work = nil
                time.end()
            }
            try await steps()
        } explain: { [self] in explain($0) }
    }
}

/// What the mail code reports on its own about the drive, for the pages that show it.
@Observable final class AccountSyncWatch {
    static let shared = AccountSyncWatch()

    /// Goes up when a sync in the background changed something.
    private(set) var changes = 0
    /// iOS asks whether Waft may use the local network, and the connection waits for the answer.
    fileprivate(set) var isAskingForNetwork = false
    @ObservationIgnored private var isListening = false

    func listen(to app: AppModel) {
        guard !isListening else { return }
        isListening = true
        app.onEvent { [weak self] event in
            switch event {
            case .accountSyncChanged: self?.changes += 1
            case .localNetworkWaiting(let isWaiting): withAnimation(Motion.standard) { self?.isAskingForNetwork = isWaiting }
            default: break
            }
        }
    }
}

#if DEBUG
extension BackupModel {
    /// Fills in the form for a scene and goes on from there. Says whether the form is open.
    func show(_ scene: String) -> Bool {
        switch scene {
        case "backup-form": form = .sample
        case "backup-conflict":
            form = .sample
            form.folder = "https://dav.example.com/backup/"
            _ = connect(isRestoring: false)
        case "backup-certificate":
            form = .sample
            form.drive = .synology
            form.folder = "https://nas.local:5006/WaftMail/"
            _ = connect(isRestoring: false)
        case "backup-network":
            form = .sample
            form.drive = .synology
            form.folder = "https://nas.local:5006/WaftMail/"
            work = .connecting
            AccountSyncWatch.shared.isAskingForNetwork = true
        default: return false
        }
        return true
    }
}

extension WebDavForm {
    static var sample: WebDavForm {
        var form = WebDavForm()
        form.folder = "https://dav.example.com/WaftMail/"
        form.user = "yuan"
        form.password = "sample"
        form.passphrase = "wind in the willows"
        return form
    }
}
#endif
