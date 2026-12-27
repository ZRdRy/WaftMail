import Network
import SafariServices
import SwiftUI

/// Signing in on the web page of the mail service.
///
/// The mail code hands out the address of that page and then listens on a port of this phone for
/// the page's answer. So the page opens inside the app: one that was left for the browser would
/// be suspended, and nobody would hear the answer.
@Observable final class WebSignIn {
    static let shared = WebSignIn()

    /// The page to show now.
    private(set) var page: WebPage?
    @ObservationIgnored private var isListening = false
    /// The latest sign-in, until the mail code is done with it.
    @ObservationIgnored private var current: Run?

    private final class Run { var wasClosed = false }

    /// Signs in and returns the mailbox, or `nil` when the user closed the page.
    /// `reauthorizing` names a mailbox to let in again, instead of adding one.
    func run(_ provider: ProviderKind, color: String? = nil, reauthorizing accountId: String? = nil, in app: AppModel) async throws -> Account? {
        listen(to: app)
        let run = Run()
        current = run
        // Approving a sign-in often means a moment in another app.
        let time = BackgroundTime("Sign-in")
        defer {
            time.end()
            if current === run {
                current = nil
                page = nil
            }
        }
        do {
            return try await app.core.signIn(provider, color: color, reauthorizing: accountId)
        } catch {
            if run.wasClosed { return nil }
            throw error
        }
    }

    /// The user closed the page. Answers in its place, so that the mail code stops waiting. If
    /// the page has answered already, this comes too late and the sign-in goes on.
    func close() {
        guard let current, !current.wasClosed else { return }
        current.wasClosed = true
        guard let page else { return }
        self.page = nil
        Self.decline(page.url)
    }

    private func listen(to app: AppModel) {
        guard !isListening else { return }
        isListening = true
        app.onEvent { [weak self] event in
            guard case .openURL(let url) = event, let self, let current, url.scheme == "https" else { return }
            if current.wasClosed { Self.decline(url) } else { page = WebPage(url) }
        }
    }

    nonisolated private static func decline(_ page: URL) {
        let query = URLComponents(url: page, resolvingAgainstBaseURL: false)?.queryItems ?? []
        func value(_ name: String) -> String? { query.first { $0.name == name }?.value }
        guard let answer = value("redirect_uri").flatMap(URLComponents.init), let state = value("state"),
              let port = answer.port.flatMap(UInt16.init).flatMap(NWEndpoint.Port.init)
        else { return }
        let connection = NWConnection(host: .ipv4(.loopback), port: port, using: .tcp)
        connection.stateUpdateHandler = { state in
            switch state {
            case .waiting, .failed: connection.cancel()
            default: break
            }
        }
        connection.start(queue: .global(qos: .userInitiated))
        let request = "GET \(answer.path)?error=access_denied&state=\(state) HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
        connection.send(content: Data(request.utf8), completion: .contentProcessed { _ in
            connection.receive(minimumIncompleteLength: 1, maximumLength: 4096) { _, _, _, _ in connection.cancel() }
        })
    }
}

#if DEBUG
extension WebSignIn {
    /// Shows `url` as the page of a sign-in that nobody finishes.
    func rehearse(_ url: URL) async -> Account? {
        current = Run()
        page = WebPage(url)
        while page != nil { try? await Task.sleep(for: .milliseconds(50)) }
        current = nil
        return nil
    }
}
#endif

struct WebPage: Identifiable {
    let url: URL
    var id: URL { url }

    init(_ url: URL) { self.url = url }
}

extension View {
    /// Shows the page of the web sign-in over this view, while it is this view that waits for it.
    func webSignInPage(while isWaiting: Bool) -> some View { modifier(WebSignInPage(isWaiting: isWaiting)) }

    /// Shows a page of a mail service, such as the one that makes passwords for mail apps.
    func servicePage(_ page: Binding<WebPage?>, onClose: @escaping () -> Void = {}) -> some View {
        background {
            SafariPresenter(page: page.wrappedValue) {
                page.wrappedValue = nil
                onClose()
            }
        }
    }
}

private struct WebSignInPage: ViewModifier {
    var isWaiting: Bool

    func body(content: Content) -> some View {
        let signIn = WebSignIn.shared
        content.background { SafariPresenter(page: isWaiting ? signIn.page : nil) { signIn.close() } }
    }
}

/// Shows a web page inside the app, with Safari's own controls. Safari closes itself when the user
/// is done with it. As a cover of SwiftUI's it would be closed a second time, and that closes the
/// sheet below it.
private struct SafariPresenter: UIViewControllerRepresentable {
    var page: WebPage?
    /// The user has closed the page.
    var onClose: () -> Void

    final class Coordinator: NSObject, SFSafariViewControllerDelegate {
        var onClose: () -> Void = {}
        private var shown: (page: URL, safari: SFSafariViewController)?

        func show(_ page: URL?, over parent: UIViewController) {
            guard page != shown?.page else { return }
            shown?.safari.dismiss(animated: true)
            shown = nil
            guard let page else { return }
            let safari = SFSafariViewController(url: page)
            safari.delegate = self
            safari.dismissButtonStyle = .close
            // What lies below stays as it is, instead of leaving the screen and coming back.
            safari.modalPresentationStyle = .overFullScreen
            shown = (page, safari)
            Task {
                // Nothing comes up while the page before is still leaving.
                while parent.presentedViewController?.isBeingDismissed == true { try? await Task.sleep(for: .milliseconds(50)) }
                if shown?.safari === safari { parent.present(safari, animated: true) }
            }
        }

        func safariViewControllerDidFinish(_ controller: SFSafariViewController) {
            shown = nil
            onClose()
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIViewController(context: Context) -> UIViewController {
        let parent = UIViewController()
        parent.view.isUserInteractionEnabled = false
        return parent
    }

    func updateUIViewController(_ parent: UIViewController, context: Context) {
        context.coordinator.onClose = onClose
        context.coordinator.show(page?.url, over: parent)
    }
}
