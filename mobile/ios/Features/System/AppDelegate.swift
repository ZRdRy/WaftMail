import SwiftUI

/// Starts what works outside the pages: the lock, the notifications, the login codes, and
/// receiving mail in the background.
final class AppDelegate: NSObject, UIApplicationDelegate {
    func application(_ application: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        AppLock.shared.start()
        MailNotices.shared.start()
        SignInCodes.shared.start()
        Presence.shared.start()
        return true
    }

    func application(
        _ application: UIApplication, configurationForConnecting session: UISceneSession, options: UIScene.ConnectionOptions
    ) -> UISceneConfiguration {
        let configuration = UISceneConfiguration(name: nil, sessionRole: session.role)
        configuration.delegateClass = SceneDelegate.self
        return configuration
    }

    func application(_ application: UIApplication, supportedInterfaceOrientationsFor window: UIWindow?) -> UIInterfaceOrientationMask {
        if UIDevice.current.userInterfaceIdiom == .pad { return .all }
        return Display.isSlender(window?.windowScene?.screen) ? .portrait : .allButUpsideDown
    }

    func applicationDidReceiveMemoryWarning(_ application: UIApplication) {
        Task { try? await AppModel.shared.core.trimMemory() }
    }
}

/// The app comes and goes, and is opened from its icon's menu or from a login code.
final class SceneDelegate: NSObject, UIWindowSceneDelegate {
    private var overlay: OverlayWindow?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        overlay = (scene as? UIWindowScene).map { OverlayWindow(windowScene: $0) }
        if let item = options.shortcutItem { perform(item) }
        self.scene(scene, openURLContexts: options.urlContexts)
    }

    func sceneWillResignActive(_ scene: UIScene) { AppLock.shared.willLeaveFront() }

    func sceneDidEnterBackground(_ scene: UIScene) {
        AppLock.shared.didLeaveScreen()
        Presence.shared.didLeaveScreen()
        QuickAction.offer()
    }

    func sceneWillEnterForeground(_ scene: UIScene) {
        AppLock.shared.willReturnToScreen()
        Presence.shared.willReturnToScreen()
    }

    func sceneDidBecomeActive(_ scene: UIScene) {
        AppLock.shared.didComeToFront()
        SignInCodes.shared.showHeld()
    }

    func windowScene(_ scene: UIWindowScene, performActionFor item: UIApplicationShortcutItem, completionHandler done: @escaping (Bool) -> Void) {
        done(perform(item))
    }

    func scene(_ scene: UIScene, openURLContexts contexts: Set<UIOpenURLContext>) {
        if contexts.contains(where: { $0.url == SignInCodeAttributes.url }) { SignInCodes.shared.openFromActivity() }
    }

    @discardableResult private func perform(_ item: UIApplicationShortcutItem) -> Bool {
        guard let action = QuickAction(rawValue: item.type) else { return false }
        AppLock.shared.whenUnlocked { action.run() }
        return true
    }
}

/// The menu of the app's icon on the home screen.
private enum QuickAction: String, CaseIterable {
    case compose, search

    /// Without a mailbox there is nothing to write from or to search.
    static func offer() {
        UIApplication.shared.shortcutItems = AppModel.shared.accounts.isEmpty ? [] : allCases.map { action in
            UIApplicationShortcutItem(
                type: action.rawValue, localizedTitle: action.title, localizedSubtitle: nil,
                icon: UIApplicationShortcutIcon(systemImageName: action.icon)
            )
        }
    }

    private var title: String {
        switch self {
        case .compose: String(localized: "写邮件")
        case .search: String(localized: "搜索")
        }
    }

    private var icon: String { self == .compose ? "square.and.pencil" : "magnifyingglass" }

    func run() {
        Task {
            let app = AppModel.shared
            guard await app.isOpened(), !app.accounts.isEmpty else { return }
            switch self {
            case .compose: app.router.compose(.new())
            case .search: app.router.show([.list(.inbox), .search(query: "")])
            }
        }
    }
}
