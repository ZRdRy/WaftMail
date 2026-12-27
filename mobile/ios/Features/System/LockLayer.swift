import SwiftUI

/// The cover over the mail, above every sheet. Nothing behind it can be touched or read.
struct LockLayer: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        let lock = AppLock.shared
        ZStack {
            if lock.isCovered { LockCover(lock: lock).statusBar().transition(.opacity) }
            // Touches reach the pages again at once, not when the cover has faded.
            if lock.isCovered { Color.clear.overlayTouches().ignoresSafeArea().allowsHitTesting(false).transition(.identity) }
        }
        .onChange(of: app.lockRequests) { lock.lockNow() }
    }
}

private struct LockCover: View {
    var lock: AppLock
    @Environment(AppModel.self) private var app

    var body: some View {
        VStack(spacing: 0) {
            VStack(spacing: 0) {
                Image("Logo").resizable().frame(width: 84, height: 84).accessibilityHidden(true)
                Text("Waft 已锁定").font(23, .bold).padding(.top, 18).padding(.bottom, 44).opacity(isLocked ? 1 : 0)
                    .accessibilityAddTraits(.isHeader)
                Button { lock.unlock() } label: { symbol }
                    .buttonStyle(.pressable(0.94))
                    .accessibilityLabel(lock.method.name)
                    .opacity(isLocked ? 1 : 0)
                Text(lock.isAsking ? "正在识别…" : lock.method.hint)
                    .font(15).foregroundStyle(.ink2).padding(.top, 16).opacity(isLocked ? 1 : 0)
                    .onTapGesture { lock.unlock() }
            }
            .multilineTextAlignment(.center)
            .frame(maxHeight: .infinity)
            .overlay(alignment: .bottom) { if let note = lock.note { done(note) } }
            Button { askForPasscode() } label: {
                Text("忘了怎么解锁？").font(15.5).foregroundStyle(.ink2).frame(minHeight: 44).padding(.horizontal, 16)
            }
                .buttonStyle(.pressable)
                .opacity(isLocked && lock.method != .passcode ? 1 : 0)
                .padding(.bottom, 7)
        }
        .padding(.horizontal, 24)
        .frame(maxWidth: .infinity)
        .ignoresSafeArea(edges: .top)
        .background {
            LinearGradient(stops: [.init(color: .skyTop, location: 0), .init(color: .paper, location: 0.62)], startPoint: .top, endPoint: .bottom)
                .ignoresSafeArea()
        }
        .contentShape(.rect)
        .allowsHitTesting(lock.state == .locked)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isModal)
    }

    private var isLocked: Bool { lock.state != .curtain }

    private var symbol: some View {
        let isDone = lock.state == .recognised
        return Image(systemName: isDone ? "checkmark" : lock.method.symbol)
            .font(.system(size: 50, weight: .light))
            .foregroundStyle(isDone ? .positive : .brand)
            .contentTransition(.symbolEffect(.replace))
            .symbolEffect(.pulse, options: .speed(1.4), isActive: lock.isAsking)
            .frame(width: 92, height: 92)
    }

    private func done(_ note: LocalizedStringResource) -> some View {
        Label { Text(note).foregroundStyle(.ink) } icon: { Image(systemName: "checkmark.circle.fill").foregroundStyle(.positive) }
            .font(15.5, .medium)
            .padding(.horizontal, 18)
            .frame(minHeight: 44)
            .background(.card, in: .capsule)
            .shadow(color: Color(hex: 0x080e22, opacity: 0.08), radius: 12, y: 6)
            .padding(.bottom, 20)
            .transition(.opacity)
    }

    private func askForPasscode() {
        app.toasts.ask(Question(title: "用手机密码解锁", text: lock.method.passcodeHint, confirm: "输入手机密码") {
            lock.unlock(passcode: true)
        })
    }
}

private extension OwnerProof {
    var name: LocalizedStringResource {
        switch self {
        case .face: "面容 ID"
        case .touch: "触控 ID"
        case .passcode: "手机密码"
        }
    }

    var symbol: String {
        switch self {
        case .face: "faceid"
        case .touch: "touchid"
        case .passcode: "lock"
        }
    }

    var hint: LocalizedStringResource {
        switch self {
        case .face: "点一下，用面容 ID 解锁"
        case .touch: "点一下，用触控 ID 解锁"
        case .passcode: "点一下，用手机密码解锁"
        }
    }

    var passcodeHint: LocalizedStringResource {
        self == .touch
            ? "触控 ID 识别不了时，可以改用这台 iPhone 的锁屏密码。"
            : "面容 ID 识别不了时，可以改用这台 iPhone 的锁屏密码。"
    }
}
