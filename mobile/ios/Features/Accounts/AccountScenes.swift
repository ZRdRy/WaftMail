#if DEBUG
import SwiftUI

/// Opens one state of the pages about mailboxes, for a picture or a test. What is typed on the
/// way there is filled in by `AddMailboxModel.show` and `BackupModel.show`.
enum AccountScenes {
    static func show(_ name: String, in app: AppModel) async -> Bool {
        switch name {
        case "welcome", "welcome-icloud", "welcome-key", "add-icloud":
            // What the user's Mac has put into iCloud.
            try? await app.core.demoICloud(["welcome": "nothing", "welcome-key": "lockedOff"][name] ?? "off")
            for account in app.accounts { try? await app.core.removeAccount(account.id) }
            await app.reload()
            if name == "add-icloud" { app.router.present(.addMailbox(.providers)) }
        case "icloud", "icloud-on", "icloud-out", "icloud-key", "icloud-emptied", "icloud-trouble":
            if name == "icloud" {
                try? await app.core.removeAccount("qq")
                await app.reload()
            }
            let states = ["icloud": "off", "icloud-out": "signedOut", "icloud-key": "locked"]
            try? await app.core.demoICloud(states[name] ?? String(name.dropFirst("icloud-".count)))
            app.router.path = [.settings(.root), .settings(.backup)]
        case "icloud-live" where Launch.isFresh: await followICloud(in: app)
        case "add", "add-search", "add-other", "add-signin", "conn", "conn-done": app.router.present(.addMailbox(.providers))
        case "add-form": app.router.present(.addMailbox(.provider(.qq)))
        case "add-web": app.router.present(.addMailbox(.provider(.outlook)))
        case "fix": app.router.present(.fixAccount(id: "qq"))
        case "fix-web": app.router.present(.fixAccount(id: "work"))
        case "acctset", "acctset-review": app.router.path = [.settings(.root), .settings(.account(id: "qq"))]
        case "acctset-web": app.router.path = [.settings(.root), .settings(.account(id: "work"))]
        case "backup":
            app.router.path = [.settings(.root), .settings(.backup)]
            try? await connectDrive(app.core)
        case "backup-start", "backup-form", "backup-conflict", "backup-certificate", "backup-network":
            app.router.path = [.settings(.root), .settings(.backup)]
        default: return false
        }
        return true
    }

    /// A new phone and a real iCloud, without a hand on the phone: takes what the welcome page offers
    /// as soon as it does, gives a template back, prints what is here every time that changes, and
    /// after a minute shows the page about sync.
    private static func followICloud(in app: AppModel) async {
        UIApplication.shared.isIdleTimerDisabled = true
        var said = "", hasAsked = false, hasGiven = false
        while !Task.isCancelled {
            let sync = app.iCloud, todos = (try? await app.core.todos()) ?? [], assistant = try? await app.core.aiConfig()
            let here = [
                "access=\(sync.status?.access.rawValue ?? "-")", "on=\(sync.isOn)", "hold=\(sync.status?.hold?.rawValue ?? "-")", "issue=\(sync.status?.issue ?? "-")",
                "offered=\(sync.waiting)", "devices=\(sync.status?.devices.map(\.kind) ?? [])",
                "mailboxes=\(app.accounts.map { "\($0.email) \($0.displayName) \($0.signature)" })",
                "templates=\(app.prefs.templates.map(\.name))", "todos=\(todos.map(\.title))",
                "assistant=\(assistant?.model ?? "-")", "key=\(assistant?.hasApiKey == true)",
            ].joined(separator: " ")
            if here != said {
                print("[icloud]", Date.now.formatted(.iso8601.time(includingFractionalSeconds: true)), here)
                said = here
            }
            if !sync.waiting.isEmpty, !hasAsked {
                hasAsked = true
                // Long enough to see the offer.
                try? await Task.sleep(for: .seconds(8))
                sync.turnOn()
            }
            if sync.isOn, sync.work == nil, !app.accounts.isEmpty, !hasGiven {
                hasGiven = true
                try? await Task.sleep(for: .seconds(8))
                app.prefs.templates.append(Prefs.Template(name: "来自 iPhone 的模板", text: "谢谢，已经收到。"))
                Task {
                    try? await Task.sleep(for: .seconds(60))
                    app.router.path = [.settings(.root), .settings(.backup)]
                }
            }
            try? await Task.sleep(for: .milliseconds(500))
        }
    }

    /// The set-up of the mailboxes is on the drive, and so is the login of one of them.
    private static func connectDrive(_ core: CoreClient) async throws {
        let preview = try await core.previewWebDav(WebDavForm.sample.setup(trusting: nil))
        try await core.confirmWebDav(token: preview.token, choices: [:])
        guard let token = try await core.prepareWebDavPasswords(["me"], recoveryKey: nil).token else { return }
        try await core.confirmWebDavPasswords(token: token)
    }
}
#endif
