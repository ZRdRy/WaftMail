import LocalAuthentication
import Observation
import SwiftUI

/// Covers the mail while the app is not in front, and asks who holds the phone before the cover
/// goes: at every launch, after the chosen time away, and when the user locked it.
@Observable final class AppLock {
    enum State {
        case open
        /// Covered for the app switcher; opens by itself when the app is in front again.
        case curtain
        case locked
        /// The owner was recognised: the cover says so and goes.
        case recognised
    }

    static let shared = AppLock()

    private(set) var state = State.open
    /// The system is looking at the face, or asking for the passcode.
    private(set) var isAsking = false
    private(set) var method = OwnerProof.face
    /// Something that was done for the user behind the cover.
    private(set) var note: LocalizedStringResource?

    @ObservationIgnored private let app = AppModel.shared
    @ObservationIgnored private let shield = PageShield()
    @ObservationIgnored private let isOwner: (_ passcode: Bool) async -> Bool
    @ObservationIgnored private var asksByItself = true
    /// Set while the app is not on the screen.
    @ObservationIgnored private var leftAt: ContinuousClock.Instant?
    @ObservationIgnored private var waiting: (() -> Void)?

    init(isOwner: @escaping (_ passcode: Bool) async -> Bool = { await OwnerProof.isGiven(passcode: $0) }) {
        self.isOwner = isOwner
    }

    var isCovered: Bool { state != .open }

    /// Goes somewhere in the app: now, or as soon as the owner has unlocked it. Of several, only
    /// the last.
    func whenUnlocked(_ action: @escaping () -> Void) {
        if state == .locked || state == .curtain && isOverdue { waiting = action } else { action() }
    }

    /// Away for so long that it has to be unlocked again.
    private var isOverdue: Bool {
        guard app.prefs.lock, let leftAt else { return false }
        return ContinuousClock.now - leftAt >= .seconds(60 * app.prefs.autoLockMinutes)
    }

    // MARK: The app comes and goes

    /// Before the first page is drawn.
    func start() {
        if app.prefs.lock { lock(byItself: true) }
    }

    func willLeaveFront() {
        if app.prefs.lock, state == .open || state == .recognised { change(to: .curtain) }
    }

    func didLeaveScreen() {
        leftAt = .now
        if app.prefs.lock, app.prefs.autoLockMinutes == 0 { lock(byItself: true) }
    }

    func willReturnToScreen() {
        if state == .locked || isOverdue { lock(byItself: true) }
        leftAt = nil
    }

    func didComeToFront() {
        if state == .curtain { change(to: .open, .easeOut(duration: 0.2)) }
        if isCovered { shield.raise() }
        if state == .locked, asksByItself { unlock() }
    }

    // MARK: Locking and unlocking

    /// From the settings. The owner is looking at the phone, so Face ID waits for the button.
    func lockNow() {
        guard state == .open else { return }
        lock(byItself: false, .spring(response: 0.26, dampingFraction: 1))
        UIAccessibility.post(notification: .screenChanged, argument: nil)
    }

    /// `passcode`: right away with the passcode of the phone, for when it does not know the face.
    func unlock(passcode: Bool = false) {
        guard state == .locked, !isAsking else { return }
        asksByItself = false
        isAsking = true
        Task {
            let isOwner = await isOwner(passcode)
            isAsking = false
            guard isOwner, state == .locked else { return }
            Haptic.success()
            change(to: .recognised, .easeOut(duration: 0.15))
            waiting?()
            waiting = nil
            try? await Task.sleep(for: .milliseconds(260))
            if state == .recognised { change(to: .open, .spring(response: 0.3, dampingFraction: 1)) }
        }
    }

    /// For someone who came to have one thing done, which needs no look at the mail: Face ID
    /// waits for the button.
    func waitForButton() { asksByItself = false }

    /// Says on the cover that it is done.
    func say(_ text: LocalizedStringResource) {
        withAnimation(Motion.standard) { note = text }
        AccessibilityNotification.Announcement(String(localized: text)).post()
    }

    private func lock(byItself: Bool, _ animation: Animation? = nil) {
        asksByItself = byItself
        method = .current
        note = nil
        guard state != .locked else { return }
        app.toasts.question = nil
        change(to: .locked, animation)
    }

    private func change(to state: State, _ animation: Animation? = nil) {
        withAnimation(animation) { self.state = state }
        guard state == .open else { return shield.raise() }
        shield.lower()
        SignInCodes.shared.showHeld()
    }
}

/// How this phone recognises its owner.
nonisolated enum OwnerProof {
    case face, touch, passcode

    #if DEBUG
    /// The scene of the lock is on a phone that knows its owner's face.
    private static let isPretended = Launch.scene == "facelock"
    #endif

    static var current: OwnerProof {
        #if DEBUG
        if isPretended { return .face }
        #endif
        let context = LAContext()
        guard context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil) else { return .passcode }
        return context.biometryType == .touchID ? .touch : .face
    }

    /// Asks the owner to show themselves. The system falls back to the passcode of the phone; a
    /// phone without one has nothing to ask for, and nothing to protect.
    @concurrent static func isGiven(passcode: Bool) async -> Bool {
        #if DEBUG
        if isPretended {
            try? await Task.sleep(for: .milliseconds(800))
            return true
        }
        #endif
        let context = LAContext()
        let reason = String(localized: "解锁后才能看到邮件")
        var problem: NSError?
        if !context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &problem) {
            return problem?.code == LAError.passcodeNotSet.rawValue
        }
        if passcode, let access = SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly, .devicePasscode, nil) {
            return (try? await context.evaluateAccessControl(access, operation: .useItem, localizedReason: reason)) ?? false
        }
        return (try? await context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)) ?? false
    }
}

/// While the app is covered, keeps everything below the cover out of reach: VoiceOver does not
/// read it, and the keyboard and the keys of a hardware keyboard belong to an empty window.
private final class PageShield {
    private var hidden: [UIWindow] = []
    private var keys: UIWindow?
    private weak var typing: UIWindow?

    /// Also for windows that came since: at launch the lock is there before them.
    func raise() {
        guard let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene else { return }
        for window in scene.windows where !(window is OverlayWindow) && !window.accessibilityElementsHidden {
            window.accessibilityElementsHidden = true
            hidden.append(window)
        }
        guard keys == nil else { return }
        typing = scene.keyWindow
        let empty = UIWindow(windowScene: scene)
        empty.frame = .zero
        empty.windowLevel = .normal - 1
        empty.rootViewController = UIViewController()
        empty.makeKeyAndVisible()
        keys = empty
    }

    func lower() {
        hidden.forEach { $0.accessibilityElementsHidden = false }
        hidden = []
        guard let empty = keys else { return }
        typing?.makeKey()
        empty.isHidden = true
        empty.windowScene = nil
        keys = nil
    }
}
