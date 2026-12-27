import UIKit

/// How the app was launched. Debug builds can open a fictional mailbox (`-demo`), go straight to
/// one state of a page (`-scene <name>`) and pick the appearance (`-theme dark`), for tests and
/// screenshots without anyone's mail. With `-fresh` the app starts like on a new phone, with real
/// servers and the iCloud of debug builds, and leaves the user's own mailboxes alone.
nonisolated enum Launch {
    #if DEBUG
    static let isDemo = CommandLine.arguments.contains("-demo")
    static let isFresh = CommandLine.arguments.contains("-fresh")
    static let scene = value(of: "-scene")
    static let theme = value(of: "-theme")
    /// The room the app takes on a large display, as in a window of its own.
    static let width = value(of: "-width").flatMap(Double.init).map { CGFloat($0) }

    private static func value(of name: String) -> String? {
        let arguments = CommandLine.arguments
        guard let at = arguments.firstIndex(of: name), at + 1 < arguments.count else { return nil }
        return arguments[at + 1]
    }
    #else
    static let isDemo = false
    private static let isFresh = false
    #endif

    /// What a launch that is not the user's own keeps its things under. It starts anew every time.
    private static let apart: String? = isDemo ? "demo" : isFresh ? "fresh" : nil
    private static let place = apart.map { FileManager.default.temporaryDirectory.appending(path: $0.capitalized) }

    static let defaults: UserDefaults = {
        guard let apart, let own = UserDefaults(suiteName: apart) else { return .standard }
        own.removePersistentDomain(forName: apart)
        return own
    }()

    /// Where files the user keeps go: the app's folder in the Files app.
    static let filesFolder = place?.appending(path: "Files") ?? URL.documentsDirectory

    /// The interface language, as the mail code names it.
    static var language: String {
        let code = Bundle.main.preferredLocalizations.first ?? "en"
        return code == "zh-Hans" ? "zh-CN" : code
    }

    @MainActor static func coreOptions() throws -> CoreOptions {
        let files = FileManager.default
        if let place { try? files.removeItem(at: place) }
        let data = place ?? URL.applicationSupportDirectory.appending(path: "Waft")
        try files.createDirectory(at: data, withIntermediateDirectories: true)
        try files.createDirectory(at: filesFolder, withIntermediateDirectories: true)
        return CoreOptions(
            dataDir: data.path(percentEncoded: false),
            filesDir: filesFolder.path(percentEncoded: false),
            language: language,
            demo: isDemo,
            keychainService: isDemo ? nil : isFresh ? "app.waftmail.ios.fresh" : "app.waftmail.ios",
            backgroundSync: !isDemo,
            deviceName: UIDevice.current.name,
            deviceKind: UIDevice.current.userInterfaceIdiom == .pad ? "ipad" : "iphone"
        )
    }
}

#if DEBUG
extension AppModel {
    /// The conversation of the fictional mailbox whose subject contains `words`, wherever it is.
    func sample(_ words: String) async -> ThreadSummary? {
        for role in [FolderRole.inbox, .snoozed, .drafts, .sent, .archive, .spam, .trash] {
            let threads = try? await core.threads(ThreadQuery(folderRole: role.rawValue))
            if let found = threads?.first(where: { $0.subject.contains(words) }) { return found }
        }
        return nil
    }
}
#endif
