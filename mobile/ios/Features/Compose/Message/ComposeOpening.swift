import SwiftUI

/// How a message comes to the page: empty, as an answer, from the drafts, or taken back.
extension ComposeModel {
    func open(_ composition: Composition) async {
        self.composition = composition
        phase = .opening
        do {
            switch composition {
            case .new(let to, let subject, let text, let from):
                self[.to] = to.flatMap(AddressRules.parse)
                self.subject = subject
                accountId = sender(from)
                isSigned = app.prefs.addsSignature
                put(text)
                if self[.to].isEmpty { await lookup.loadFavourites() }
                finishOpening()
            case .reply(let thread, let message, let all, let spam, let text):
                try await openAnswer(to: message, in: thread, all ? .replyAll : .reply, spam: spam, text: text)
            case .forward(let thread, let message, let spam):
                try await openAnswer(to: message, in: thread, .forward, spam: spam)
            case .aiReply(let thread, let message, let all, let intent, let tone, let instruction):
                let answered = try await openAnswer(to: message, in: thread, all ? .replyAll : .reply, spam: false)
                drafting.reply(to: answered, all: all, intent: intent, tone: tone, instruction: instruction)
            case .draft(let message, let confirmUncertain):
                try await openDraft(message, confirmUncertain: confirmUncertain)
            case .restored(let request):
                kind = request.inReplyTo == nil ? .new : .reply
                fill(request)
                // One that was never a draft is a new message with something in it already.
                if request.draftId == nil { isSigned = app.prefs.addsSignature } else { cameWithText = true }
                finishOpening()
            }
        } catch is ComposeUnsure {
            phase = .unsure
        } catch {
            phase = .failed(error.localizedDescription)
        }
    }

    /// Opens it again after it failed, or although an earlier attempt to send it may have worked.
    func openAgain() {
        guard var composition else { return }
        if phase == .unsure, case .draft(let message, _) = composition { composition = .draft(messageId: message, confirmUncertain: true) }
        Task { await open(composition) }
    }

    private func finishOpening() {
        phase = .ready
        opened = request
        openedCheck.account = account?.email ?? ""
        showsAllFields = !self[.cc].isEmpty || !self[.bcc].isEmpty
        Task { await learnNames() }
    }

    private func put(_ text: String) {
        cameWithText = !HTMLText.trimmed(text).isEmpty
        body = ComposeBody(text: RichText(plain: cameWithText ? text : ""))
        editor.load(body.text)
    }

    /// The mailbox a new message goes out from: the wanted one, else the one chosen in the
    /// settings, else the one on screen, else the one that was added first, wherever it stands
    /// among the others. One that only receives is passed over if another sends.
    private func sender(_ wanted: String?) -> String {
        let choices = [wanted, app.prefs.defaultFrom, app.scope].compactMap(app.account)
        let oldest = app.accounts.sorted { $0.createdAt < $1.createdAt }
        let working = oldest.filter { !$0.needsReauth } + oldest
        return (choices.first(where: \.canSend) ?? working.first(where: \.canSend) ?? choices.first ?? working.first)?.id ?? ""
    }

    // MARK: Answers

    @discardableResult
    private func openAnswer(
        to messageId: String?, in threadId: String, _ mode: ReplyFields.Mode, spam: Bool, text: String = ""
    ) async throws -> MessageDetail {
        let messages = try await core.thread(threadId, spam: spam)?.messages ?? []
        guard let message = messages.first(where: { $0.id == messageId }) ?? ReplyFields.latest(of: messages) else {
            throw CoreError(message: String(localized: "找不到要回复或转发的原邮件"))
        }
        guard let account = app.account(message.accountId) else {
            throw CoreError(message: String(localized: "找不到原邮件的发件账号，请刷新后重试"))
        }
        let fields = ReplyFields(to: message, mode: mode, own: account.email, others: app.accounts.filter { $0.id != account.id }.map(\.email))
        let people = messages.flatMap { [$0.from] + $0.to + $0.cc + ($0.replyTo ?? []) }
        func named(_ addresses: [String]) -> [Recipient] {
            addresses.map { address in
                let known = people.first { ReplyFields.key($0.email) == ReplyFields.key(address) && !$0.name.isEmpty && $0.name != $0.email }
                return Recipient(email: address, name: known?.name ?? "")
            }
        }

        kind = mode == .forward ? .forward : .reply
        self.accountId = account.id
        self[.to] = named(fields.to)
        self[.cc] = named(fields.cc)
        subject = fields.subject
        (inReplyTo, references, notice) = (fields.inReplyTo, fields.references, fields.notice)
        self.threadId = message.threadId
        isSigned = app.prefs.addsSignature
        put(text)
        if mode == .forward {
            files = message.attachments.map { ComposeFile(name: $0.filename, mimeType: $0.mimeType, size: $0.size, isAwaited: true) }
        } else {
            openedCheck = SendCheck.Opened(recipients: everyone, isReply: true, notice: notice)
        }
        answered = message
        originalState = .loading
        finishOpening()
        fetchOriginal()
        return message
    }

    /// Brings in the text of the original and its files. They are usually on the phone.
    func fetchOriginal() {
        guard let message = answered else { return }
        originalState = .loading
        Task {
            do {
                let quote = try await quote(of: message)
                asOpened { original = quote.map(KeptOriginal.init) }
                if files.contains(where: \.isAwaited) {
                    let copies = try await core.forwardAttachments(message.id)
                    asOpened { arrive(copies) }
                }
                originalState = .settled
            } catch {
                originalState = .failed(error.localizedDescription)
            }
        }
    }

    private func quote(of message: MessageDetail) async throws -> ReplyQuote? {
        var message = message
        if message.htmlBody.isEmpty, message.textBody.isEmpty, let version = message.bodyVersion,
           let body = try await core.body(of: message.id, version: version) {
            (message.htmlBody, message.textBody) = (body.htmlBody, body.textBody)
        }
        return await Self.quote(of: message, kind == .forward ? .forward : .quote)
    }

    @concurrent nonisolated private static func quote(of message: MessageDetail, _ cleaner: HTMLCleaner) async -> ReplyQuote? {
        ReplyQuote(of: message, cleaner: cleaner)
    }

    /// The files take the places that were kept for them. One that was taken out meanwhile stays out.
    private func arrive(_ copies: [ComposeAttachment]) {
        var copies = copies
        files = files.compactMap { file in
            guard file.isAwaited else { return file }
            guard let index = copies.firstIndex(where: { $0.filename == file.name }) else { return nil }
            let copy = copies.remove(at: index)
            var file = file
            (file.mimeType, file.size, file.state, file.isAwaited) = (copy.mimeType, copy.size ?? file.size, .ready(copy), false)
            return file
        }
    }

    /// Goes on without the original that could not be fetched.
    func leaveOriginalOut() {
        files.removeAll(where: \.isAwaited)
        originalState = .settled
    }

    /// Changes that are part of opening the message do not count as the writer's own.
    private func asOpened(_ change: () -> Void) {
        let wasUntouched = isUntouched
        withAnimation(Motion.standard) { change() }
        if wasUntouched { opened = request }
    }

    // MARK: Drafts

    private func openDraft(_ messageId: String, confirmUncertain: Bool) async throws {
        kind = .draft
        let saved = await savedDraft(messageId)
        if saved?.localState == "uncertain", !confirmUncertain { throw ComposeUnsure() }
        guard let request = try await core.editDraft(messageId, confirmUncertain: confirmUncertain) else {
            throw CoreError(message: String(localized: "找不到这封草稿，它可能已经发出或删除了"))
        }
        ComposeDesk.shared.didStop(messageId)
        fill(request)
        if saved?.localState == "failed" {
            failure = ComposeDesk.shared.failure(of: messageId) ?? ComposeFailure(date: Date(ms: saved?.date ?? 0))
        }
        if id != messageId { replacedDraft = messageId }
        finishOpening()
        if replacedDraft == nil { (hasDraft, kept) = (true, opened) }
    }

    /// The draft as the lists have it: it says what became of sending it.
    private func savedDraft(_ id: String) async -> MessageDetail? {
        let query = ThreadQuery(folderRole: FolderRole.drafts.rawValue, limit: 60)
        for thread in (try? await core.threads(query)) ?? [] {
            if let message = try? await core.thread(thread.id)?.messages.first(where: { $0.id == id }) { return message }
        }
        return nil
    }

    private func fill(_ request: ComposeRequest) {
        if let draft = request.draftId { id = draft }
        accountId = request.accountId
        (self[.to], self[.cc], self[.bcc]) = (request.to.map(Self.person), request.cc.map(Self.person), request.bcc.map(Self.person))
        // sent or stored without one, it got these words in its place
        subject = ["(无主题)", String(localized: "(无主题)")].contains(request.subject) ? "" : request.subject
        (inReplyTo, references, threadId) = (request.inReplyTo, request.references, request.threadId)
        files = request.attachments.map(ComposeFile.init)
        body = HTMLText.trimmed(request.htmlBody).isEmpty ? ComposeBody(text: RichText(plain: request.textBody)) : ComposeBody(html: request.htmlBody)
        original = body.original
        isSigned = body.signature != nil
        editor.load(body.text)
        if inReplyTo != nil { openedCheck = SendCheck.Opened(recipients: everyone, isReply: true) }
    }

    nonisolated private static func person(_ address: String) -> Recipient { AddressRules.parse(address).first ?? Recipient(email: address) }

    /// The names of people of whom only the address is known.
    private func learnNames() async {
        for person in everyone where person.name.isEmpty && person.isSendable {
            guard let found = try? await core.contacts(matching: person.email),
                  let known = found.first(where: { $0.email.lowercased() == person.id }), !known.name.isEmpty else { continue }
            replace(person, with: Recipient(email: person.email, name: known.name))
        }
    }
}

/// An earlier attempt to send the draft may have worked.
private struct ComposeUnsure: Error {}

extension Account {
    var canSend: Bool { serverConfig.receiveOnly != true }
}
