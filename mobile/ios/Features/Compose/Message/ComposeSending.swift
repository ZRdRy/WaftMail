import SwiftUI

/// Sending: first a look at the message, then into the outbox.
extension ComposeModel {
    /// What the look found. The page asks about it before anything is sent.
    struct Doubts: Identifiable {
        let id = UUID()
        var warnings: [SendWarning]
    }

    func send() async {
        guard phase == .ready, !isSending, doubts == nil else { return }
        if drafting.isWriting { return app.toasts.show("AI 还没写完，等它写完或停下再发", icon: "sparkles") }
        commitTyped()
        guard !everyone.isEmpty else {
            Haptic.warning()
            shakes += 1
            return setFocus(.to)
        }
        if let bad = everyone.first(where: { !$0.isSendable }) {
            Haptic.warning()
            return app.toasts.show(bad.lacksEnding ? "\(bad.email) 少了后缀，改好才能发送" : "\(bad.email) 不是完整的地址，改好才能发送", icon: "exclamationmark.circle")
        }
        guard let account else { return }
        guard account.canSend else { return askAboutReceiveOnly(account) }
        if isReadingFiles { return app.toasts.show("附件还没读完，稍等一下再发", icon: "paperclip") }
        guard originalState == .settled else {
            return app.toasts.show(originalState == .loading ? "正在取原文，稍等一下再发" : "原文没有取到，请重试，或者选择不带原文", icon: "exclamationmark.circle")
        }
        isSending = true
        let checked = request
        let warnings = await warnings(from: account)
        isSending = false
        // What was written meanwhile has not been looked at.
        guard request == checked, !drafting.isWriting else { return }
        if warnings.isEmpty { await deliver() } else { doubts = Doubts(warnings: warnings) }
    }

    private func askAboutReceiveOnly(_ account: Account) {
        let others = app.accounts.filter { $0.canSend && $0.id != account.id }
        app.toasts.ask(Question(
            title: "这个邮箱现在只收信", text: "\(account.email) 还没有开启发信。打开后就能从这里发送。", confirm: "开启发信",
            other: others.isEmpty ? nil : ("换个账号发", { [weak self] in
                guard let self else { return }
                withAnimation(Motion.standard) { self.showsAllFields = true }
                if others.count == 1 { self.setAccount(others[0].id) } else { self.senderChoices = others }
            })
        ) { [weak self] in self?.visit(.settings(.account(id: account.id))) })
    }

    // MARK: The look before sending

    private func warnings(from account: Account) async -> [SendWarning] {
        let text = editor.text.plainText
        let sending = SendCheck.Sending(account: account.email, recipients: everyone, subject: subject, text: text, hasAttachments: !files.isEmpty)
        var warnings = SendCheck.warnings(opened: openedCheck, sending: sending, contacts: await similarContacts())
        if files.isEmpty, !warnings.contains(.missingAttachment), !HTMLText.trimmed(text).isEmpty, await seemsToLackAttachment(text) {
            warnings.append(.missingAttachment)
        }
        return warnings
    }

    /// Contacts named like the people the message goes to, to notice a slip after the `@`.
    private func similarContacts() async -> [Recipient] {
        var found: [Recipient] = []
        for person in everyone {
            guard let name = person.email.split(separator: "@").first else { continue }
            let contacts = (try? await core.contacts(matching: "\(name)@")) ?? []
            found += contacts.map { Recipient(email: $0.email, name: $0.name) }
        }
        return found
    }

    /// Asks the sorting model, if it is on and answers in time.
    private func seemsToLackAttachment(_ text: String) async -> Bool {
        let core = core, subject = subject
        return await withTaskGroup(of: Bool.self) { group in
            group.addTask {
                guard let config = try? await core.decisionConfig(), config.enabled, config.sendCheck,
                      let chance = try? await core.checkDraft(subject: subject, text: text) else { return false }
                return chance >= 0.7
            }
            group.addTask {
                try? await Task.sleep(for: .seconds(2.5))
                return false
            }
            let answer = await group.next() ?? false
            group.cancelAll()
            return answer
        }
    }

    // MARK: Into the outbox

    func deliver() async {
        guard !isSending else { return }
        pause?.cancel()
        isSending = true
        defer { isSending = false }
        var request = request
        request.subject = HTMLText.trimmed(subject)
        if request.subject.isEmpty { request.subject = String(localized: "(无主题)") }
        let delay = app.settings.sendDelaySeconds
        do {
            let queued = try await lane.run { [core, request] in try await core.queueSend(request, delay: delay) }
            (hasDraft, kept, isHeldBack, failure) = (true, request, false, nil)
            await dropReplacedDraft()
            await archiveAnswered()
            ComposeDesk.shared.didSend(self, queued)
        } catch {
            app.toasts.show(error: error)
            isSending = false
            await save()
        }
    }

    private func archiveAnswered() async {
        guard app.settings.archiveAfterReply, inReplyTo != nil, let threadId,
              let thread = try? await core.thread(threadId)?.summary, thread.inInbox else { return }
        archived = thread
        app.mail.archive([thread], quiet: true)
    }

    /// Takes the message back before it goes out. Returns false when it was too late.
    func takeBack(_ deliveryId: String) async throws -> Bool {
        guard try await lane.run({ [core] in try await core.undoSend(deliveryId) }) != nil else { return false }
        if let archived { app.mail.moveToInbox([archived], quiet: true) }
        archived = nil
        return true
    }
}

extension Recipient {
    /// `name@example`, without the end of the address.
    nonisolated var lacksEnding: Bool { !isSendable && !AddressRules.isIncomplete(email) && !email.contains(where: \.isWhitespace) }
}
