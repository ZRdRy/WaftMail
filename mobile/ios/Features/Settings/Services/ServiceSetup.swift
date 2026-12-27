import SwiftUI

/// What a service answered when it was tried.
struct ServiceAnswer {
    var ok: Bool
    /// What is wrong and how to put it right, in the interface language.
    var message: String
    /// The service's own words.
    var detail = ""
    var milliseconds: Int
    /// What it made of a sample text.
    var sample: String?
}

/// How the last try of a service went.
enum ServiceCheck: Equatable {
    case trying
    case works(milliseconds: Int, sample: String?)
    case fails(message: String, detail: String)
}

/// A service the user may bring a key for, as its settings page shows it.
///
/// Nothing waits for a save button: fields are kept when editing ends. A new key is tried first
/// and kept once the service accepts it; after any other change the key already kept is tried
/// again. Keys go to the keychain and never come back, only whether there is one.
@Observable class ServiceSetup {
    @ObservationIgnored let app: AppModel
    /// A new key being typed.
    var key = ""
    private(set) var check: ServiceCheck?
    private(set) var isLoaded = false
    /// Another service was just chosen: whether there is a key for it is about to be known.
    private(set) var isSwitching = false

    @ObservationIgnored private var triedKey = ""
    /// Counts the tries, so that the answer to an earlier one is not taken for the latest.
    @ObservationIgnored private var round = 0
    @ObservationIgnored private var lastSave: Task<Bool, Never>?
    @ObservationIgnored private var isShown = false

    init(app: AppModel) { self.app = app }

    // MARK: What each service does its own way

    /// A key for the service on the page is kept.
    var hasKey: Bool { false }
    /// What has to be filled in before the service can be tried, a key aside.
    var missing: LocalizedStringResource? { nil }
    var needsKey: Bool { true }
    /// A field differs from what is kept.
    var isChanged: Bool { false }
    /// The fields are complete enough to be kept.
    var canSave: Bool { true }

    /// Reads what is kept, and returns how to put it on the page.
    func read() async throws -> () -> Void { {} }
    /// The page shows again: what another page may have changed.
    func refresh() async {}
    /// Trims the fields and fills in what may be left out.
    func tidy() {}
    /// Keeps the page as it is at this moment, once it is its turn. Without a key the one kept
    /// stays, an empty one removes it.
    func save(key: String?) -> () async throws -> Void { {} }
    func ask(key: String?) async throws -> ServiceAnswer { throw CancellationError() }
    /// A new key is about to be kept.
    func acceptKey() {}
    /// Puts back the switches a refused save should have moved.
    func revert() {}

    // MARK: What the page does

    var typedKey: String { key.trimmingCharacters(in: .whitespacesAndNewlines) }

    /// What is still missing, as the row that tries the service says it.
    var gap: LocalizedStringResource? {
        missing ?? (needsKey && !hasKey && !isSwitching && typedKey.isEmpty ? "还差密钥" : nil)
    }

    func appear() async {
        isShown = true
        guard !isLoaded else { return await refresh() }
        do {
            let show = try await read()
            withTransaction(.still) {
                show()
                isLoaded = true
            }
        } catch is CancellationError {
        } catch {
            app.toasts.show(error: error)
        }
    }

    func leave() {
        isShown = false
        commit()
    }

    /// Editing ended, or a key was pasted.
    func commit() {
        guard isLoaded else { return }
        tidy()
        let isKept = isChanged && canSave
        if isKept { store() }
        guard missing == nil else { return }
        if !typedKey.isEmpty, typedKey != triedKey {
            tryService()
        } else if isKept, let save = lastSave {
            // Whether a key fits the new address is known once it is kept.
            Task { if await save.value, hasKey { tryService() } }
        }
    }

    /// Asks the service with the key being typed, else the one kept.
    func tryService() {
        tidy()
        guard gap == nil else { return }
        round += 1
        let current = round
        let typed = typedKey
        triedKey = typed
        check = .trying
        Task {
            _ = await lastSave?.value
            guard current == round else { return }
            var answer: ServiceAnswer
            do { answer = try await ask(key: typed.isEmpty ? nil : typed) } catch {
                answer = ServiceAnswer(ok: false, message: error.localizedDescription, milliseconds: 0)
            }
            guard current == round else { return }
            guard answer.ok else {
                check = .fails(message: answer.message, detail: answer.detail)
                if !isShown, !typed.isEmpty { app.toasts.show("密钥没有保存：\(answer.message)", icon: "key.slash", seconds: 6) }
                return
            }
            if !typed.isEmpty { guard await keep(typed) else { return } }
            check = .works(milliseconds: answer.milliseconds, sample: answer.sample)
        }
    }

    /// Keeps a key the service did not accept, such as when it cannot be reached right now.
    func keepAnyway() {
        let typed = typedKey
        guard !typed.isEmpty else { return }
        round += 1
        Task { if await keep(typed) { check = nil } }
    }

    private func keep(_ typed: String) async -> Bool {
        acceptKey()
        guard await store(key: typed).value else { return false }
        if typedKey == typed { key = "" }
        return true
    }

    func askToRemoveKey() {
        app.toasts.ask(Question(title: "清除密钥？", text: "要再用这个服务，得重新填写密钥。", confirm: "清除密钥", isDestructive: true) {
            self.forgetTries()
            Task { if await self.store(key: "").value { self.app.toasts.show("已清除密钥", icon: "key.slash") } }
        })
    }

    /// Another service was chosen: nothing typed or tried belongs to it.
    func forgetTries() {
        round += 1
        key = ""
        triedKey = ""
        check = nil
    }

    /// Keeps the service just chosen, which also tells whether there is a key for it.
    func storeSwitch() {
        let save = store()
        isSwitching = true
        Task {
            _ = await save.value
            if save == lastSave { isSwitching = false }
        }
    }

    /// Keeps the page as it is now. Each save waits for the one before, so that none is overtaken.
    @discardableResult func store(key: String? = nil) -> Task<Bool, Never> {
        let before = lastSave
        let work = save(key: key)
        let save = Task {
            _ = await before?.value
            do {
                try await work()
                return true
            } catch {
                revert()
                round += 1
                check = .fails(message: error.localizedDescription, detail: "")
                if !isShown { app.toasts.show(error: error) }
                return false
            }
        }
        lastSave = save
        return save
    }
}
