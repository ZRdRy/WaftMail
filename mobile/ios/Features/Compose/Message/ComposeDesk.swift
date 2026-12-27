import SwiftUI

/// The messages whose page is closed but which are not done with: put aside at the bottom of the
/// lists, or just sent and still to be taken back. It also hears what became of mail that was sent.
final class ComposeDesk {
    static let shared = ComposeDesk(app: .shared)

    private let app: AppModel
    /// Everything about them stays, down to the caret.
    private var waiting: [ComposeModel] = []
    /// The messages on screen, and which page of the router each is on.
    private var open: [ComposeModel] = []
    private var pages: [UUID: ComposeModel] = [:]
    private var isListening = false

    init(app: AppModel) {
        self.app = app
        outbox = app.prefs.store.stringArray(forKey: "compose.outbox") ?? []
        let saved = app.prefs.store.data(forKey: "compose.failures")
        failures = saved.flatMap { try? JSONDecoder().decode([String: ComposeFailure].self, from: $0) } ?? [:]
    }

    // MARK: Opening

    /// The message on a page of the router. It stays the same one when the page moves elsewhere.
    func model(for composition: Composition, on page: UUID) -> ComposeModel {
        if let model = pages[page], isOpen(model) { return model }
        let model = model(for: composition)
        pages[page] = model
        return model
    }

    /// The message for a page: one that is waiting, just as it was, or a new one.
    func model(for composition: Composition) -> ComposeModel {
        listen()
        let id: String? = switch composition {
        case .restored(let request): request.draftId
        case .draft(let message, _): message
        default: nil
        }
        if let model = waiting.first(where: { $0.id == id }) {
            takeOff(model)
            if !outbox.contains(model.id) {
                open.append(model)
                return model
            }
            // It is on its way out. Opening it anew from the drafts stops that.
            if app.toasts.current?.isCountdown == true { app.toasts.finish() }
        }
        let model = ComposeModel(app: app)
        open.append(model)
        Task { await model.open(composition) }
        return model
    }

    func isOpen(_ model: ComposeModel) -> Bool { open.contains { $0 === model } }

    /// Whether the message is on screen or waits to be taken up again.
    func holds(_ model: ComposeModel) -> Bool { isOpen(model) || waiting.contains { $0 === model } }

    /// The message on screen.
    var current: ComposeModel? { open.last }

    /// The message a sheet over its page is about.
    func openMessage(_ id: String) -> ComposeModel? { open.first { $0.id == id } }

    /// Leaves the bottom of the lists.
    private func takeOff(_ model: ComposeModel) {
        waiting.removeAll { $0 === model }
        guard app.router.docked.contains(where: { $0.id == model.dockId }) else { return }
        withAnimation(Motion.standard) { app.router.docked.removeAll { $0.id == model.dockId } }
    }

    // MARK: Closing

    /// The page is gone. Unless something else was decided, the message waits at the bottom of
    /// the lists.
    func didClose(_ model: ComposeModel) {
        guard isOpen(model) else { return }
        open.removeAll { $0 === model }
        pages = pages.filter { $0.value !== model }
        model.keyboard.dropPanels()
        model.drafting.leave()
        model.commitTyped()
        // What was open over the page is not opened again with it.
        (model.extra, model.doubts, model.senderChoices) = (nil, nil, [])
        switch model.ending {
        case .waiting: putAside(model)
        case .drafts: keep(model, "已存到草稿箱")
        case .discarded: throwAway(model)
        case .sent: break
        }
        model.ending = .waiting
    }

    /// Nobody would miss it, so nothing stays of it. A draft stays as it was opened.
    private func forget(_ model: ComposeModel) {
        if model.kind == .draft, !model.isEmpty {
            Task { await save(model) }
        } else {
            app.attempt { _ = try await model.discard() }
        }
    }

    private func putAside(_ model: ComposeModel) {
        guard model.phase == .ready, !model.isUntouched else { return forget(model) }
        dock(model)
        Task { await save(model) }
    }

    /// Shows the message at the bottom of the lists.
    private func dock(_ model: ComposeModel) {
        guard !waiting.contains(where: { $0 === model }) else { return }
        waiting.append(model)
        let name = model.everyone.first?.title
        withAnimation(Motion.standard) {
            app.router.docked.append(Router.Docked(
                id: model.dockId, title: HTMLText.trimmed(model.subject).isEmpty ? String(localized: "新邮件") : model.subject,
                detail: name.map { String(localized: "给 \($0)") } ?? "",
                resume: { [weak self] in self?.reopen(model) },
                close: { [weak self] in
                    self?.takeOff(model)
                    self?.keep(model, "已收进草稿箱")
                }))
        }
    }

    private func reopen(_ model: ComposeModel) {
        // A second tap, before its page is there.
        let isComing = app.router.presented.contains {
            if case .sheet(.compose(.restored(let request))) = $0.content { request.draftId == model.id } else { false }
        }
        guard !isComing else { return }
        model.isDiscarded = false
        if !waiting.contains(where: { $0 === model }) { waiting.append(model) }
        app.router.compose(.restored(model.request))
    }

    /// A message that cannot be kept stays at the bottom of the lists, and is tried again:
    /// nothing that was written gets lost.
    @discardableResult
    private func save(_ model: ComposeModel) async -> Bool {
        if await model.save() { return true }
        if !isOpen(model) { dock(model) }
        model.saveSoon(after: ComposeModel.retryDelay)
        app.toasts.show("草稿没有存下来：\(model.saveProblem ?? "")", icon: "exclamationmark.circle", seconds: 8, undoTitle: "打开") {
            self.reopen(model)
        }
        return false
    }

    private func keep(_ model: ComposeModel, _ note: LocalizedStringResource) {
        guard model.phase == .ready, !model.isUntouched else { return forget(model) }
        Task {
            guard await save(model) else { return }
            app.toasts.show(note, icon: "doc.text", undoTitle: "舍弃") { self.throwAway(model) }
        }
    }

    private func throwAway(_ model: ComposeModel) {
        app.attempt {
            let gone = try await model.discard()
            self.app.toasts.show("草稿已舍弃", icon: "trash") {
                self.app.attempt {
                    if let gone {
                        try await self.app.core.restore(gone)
                        model.hasDraft = true
                    }
                    self.reopen(model)
                }
            }
        }
    }

    // MARK: Sent mail

    /// Sent and not heard of yet.
    private var outbox: [String] { didSet { app.prefs.store.set(outbox, forKey: "compose.outbox") } }
    private var failures: [String: ComposeFailure] {
        didSet { app.prefs.store.set(try? JSONEncoder().encode(failures), forKey: "compose.failures") }
    }

    func failure(of draft: String) -> ComposeFailure? { failures[draft] }

    /// The message is not on its way any more: it is being written again.
    func didStop(_ draft: String) { outbox.removeAll { $0 == draft } }

    /// The message is in the outbox: its page closes, and for a moment it can be taken back.
    func didSend(_ model: ComposeModel, _ queued: QueuedDelivery) {
        failures[queued.deliveryId] = nil
        outbox.append(queued.deliveryId)
        model.ending = .sent
        let seconds = Date(ms: queued.sendAt).timeIntervalSinceNow
        SendFlight.fly()
        app.router.dismiss()
        guard seconds > 0.5 else { return }
        waiting.append(model)
        Task {
            try? await Task.sleep(for: .milliseconds(260))
            app.toasts.countDown("即将发出", seconds: max(1, seconds - 0.26)) {
                self.takeBack(model, queued.deliveryId)
            } onEnd: {
                self.takeOff(model)
            }
        }
    }

    private func takeBack(_ model: ComposeModel, _ deliveryId: String) {
        app.attempt {
            guard try await model.takeBack(deliveryId) else {
                self.takeOff(model)
                return self.app.toasts.show("已经发出去了，来不及撤销", icon: "paperplane")
            }
            self.didStop(deliveryId)
            self.reopen(model)
        }
    }

    /// From now on, mail that could not be sent is reported. Also mail from before the app was
    /// opened: it goes out as soon as it runs.
    func listen() {
        guard !isListening else { return }
        isListening = true
        app.onEvent { [weak self] event in
            if case .delivery(let response) = event { self?.didDeliver(response) }
        }
    }

    func didDeliver(_ response: SendResponse) {
        switch response.outcome {
        case .sent:
            if app.toasts.current == nil || app.toasts.current?.isCountdown == true { app.toasts.show("已发送", icon: "paperplane", seconds: 1.8) }
            Task { await clearOutbox() }
        case .failed, .uncertain:
            Task { await report(response) }
        case .queued:
            break
        }
    }

    /// The drafts of mail that was sent from here, and is not on its way any more.
    private func returned() async -> [MessageDetail] {
        let query = ThreadQuery(folderRole: FolderRole.drafts.rawValue, limit: 60)
        var found: [MessageDetail] = []
        for thread in (try? await app.core.threads(query)) ?? [] {
            found += (try? await app.core.thread(thread.id)?.messages.filter { $0.isDraft && outbox.contains($0.id) }) ?? []
        }
        return found
    }

    /// What is not among the drafts any more has gone out.
    private func clearOutbox() async {
        let left = Set(await returned().map(\.id))
        outbox.removeAll { !left.contains($0) }
    }

    /// A note that nobody sees is of no use.
    private func untilInFront() async {
        guard UIApplication.shared.applicationState != .active else { return }
        for await _ in NotificationCenter.default.notifications(named: UIApplication.didBecomeActiveNotification).map({ _ in }) { return }
    }

    private func report(_ response: SendResponse) async {
        let state = response.outcome == .failed ? "failed" : "uncertain"
        guard let draft = await returned().first(where: { $0.localState == state }) else { return }
        outbox.removeAll { $0 == draft.id }
        waiting.removeAll { $0.id == draft.id }
        failures[draft.id] = ComposeFailure(date: .now, detail: CoreText.localized(response.detail))
        await untilInFront()
        Haptic.warning()
        if response.outcome == .failed {
            app.toasts.show("没有发出去，草稿还在", icon: "exclamationmark.circle", seconds: 10, undoTitle: "打开") { [app] in
                app.router.compose(.draft(messageId: draft.id))
            }
        } else {
            app.toasts.ask(Question(
                title: "可能已经发出去了", text: "上次投递结果未知。请先到“已发送”核对，没有的话再继续编辑，重新发送。", confirm: "去核对",
                other: ("继续编辑", { [app] in app.router.compose(.draft(messageId: draft.id, confirmUncertain: true)) })
            ) { [app] in app.router.visit(.list(MailList(role: .sent))) })
        }
    }
}
