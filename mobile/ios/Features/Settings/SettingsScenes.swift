#if DEBUG
import SwiftUI

/// Opens a page of the settings the way it looks in use, for screenshots and tests.
enum SettingsScenes {
    static func show(_ name: String, in app: AppModel) async -> Bool {
        guard let page = pages[name] else { return false }
        await prepare(page, in: app)
        app.router.show(page == .root ? [.settings(.root)] : [.settings(.root), .settings(page)])
        if name == "notes" { app.router.present(.releaseNotes) }
        if name == "denied" { NotificationAccess.pretended = .denied }
        return true
    }

    private static let pages: [String: SettingsPage] = [
        "settings": .root, "general": .general, "notifications": .notifications, "swipeset": .swipes, "lock": .lock,
        "reading": .reading, "senders": .imageSenders, "writing": .writing, "trans": .translation, "aiset": .ai,
        "ai-reply": .aiReply, "todoset": .todos, "contacts": .contacts, "shortcuts": .shortcuts, "about": .about,
        "notes": .about, "denied": .notifications, "order": .accountOrder,
    ]

    private static func prepare(_ page: SettingsPage, in app: AppModel) async {
        switch page {
        case .root, .ai, .todos:
            await setUpAI(app)
        case .notifications:
            NotificationAccess.pretended = .allowed
        case .lock:
            app.prefs.lock = true
        case .reading, .imageSenders:
            for sender in ["letters@lumen.example", "hello@focuswell.example", "news@island-coffee.example"] {
                try? await app.core.allowImageSender(sender)
            }
        case .contacts:
            // A file to import: two new people, one already known and a mistake.
            let csv = "姓名,邮箱\n顾南乔,gu@tidepool.example\n\"Moreau, Camille\",camille@lumen.example\n林晓雯,xiaowen@studio.example\n没有地址,-"
            try? Data(csv.utf8).write(to: .documentsDirectory.appending(path: "通讯录.csv"))
        case .writing:
            app.prefs.defaultFrom = app.accounts.last { $0.serverConfig.receiveOnly != true && !$0.needsReauth }?.id
        case .translation:
            guard let config = try? await app.core.translationConfig() else { return }
            _ = try? await app.core.saveTranslationConfig(SaveTranslationConfigRequest(
                provider: "bing", targetLanguage: "", autoTranslate: "manual", deeplEndpoint: config.deeplEndpoint,
                microsoftRegion: "global", customBaseUrl: "", customModel: ""
            ))
        default:
            break
        }
    }

    /// Both models, with keys that open nothing.
    private static func setUpAI(_ app: AppModel) async {
        let service = AIService.all[0]
        _ = try? await app.core.saveAIConfig(SaveAiConfigRequest(
            enabled: true, providerPreset: service.id, baseUrl: service.address, model: service.model, autoAnalyzePhishing: true, apiKey: "sample-key"
        ))
        _ = try? await app.core.saveDecisionConfig(SaveDecisionConfigRequest(
            enabled: true, provider: "jev", baseUrl: "", model: "", protocol: "systemone",
            reply: true, categories: true, sendCheck: true, phishing: true, apiKey: "sample-key"
        ))
    }
}
#endif
