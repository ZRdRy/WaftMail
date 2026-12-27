import SwiftUI

@main
struct WaftApp: App {
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var delegate

    init() { WaftCommands.prepare() }

    var body: some Scene {
        WindowGroup { RootView().environment(AppModel.shared) }
            .commands { WaftCommands() }
    }
}
