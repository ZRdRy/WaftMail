import SwiftUI

extension AppModel {
    /// The server turned the saved password or login down: nothing comes until the user helps.
    func isLockedOut(_ account: Account) -> Bool { account.needsReauth || syncStatuses[account.id]?.needsReauth == true }
}

/// How receiving mail is going, in a few words.
struct SyncState {
    let app: AppModel
    var pull: PullToFetch?
    var now = Date.now

    private var accounts: [Account] { app.accounts.filter { app.scope == nil || $0.id == app.scope } }

    private var last: Date? {
        Self.last(accounts, failing: Set(accounts.filter { app.isLockedOut($0) || app.syncStatuses[$0.id]?.state == "error" }.map(\.id)))
    }

    /// The first mail of a mailbox is still to come: an empty list does not mean that all is done.
    var isFirst: Bool { last == nil }

    var text: Text {
        if pull?.phase == .fetching { return Text("正在收信…") }
        switch pull?.outcome {
        case .received(let count)?: return Text("收到 \(count) 封新邮件")
        case .nothingNew?: return Text("没有新邮件")
        case .offline?: return Text("没有网络")
        case .failed?: return Text("没有收到，稍后再试")
        case nil: break
        }
        if app.isOffline { return Text("没有网络") }
        let running = accounts.compactMap { app.syncStatuses[$0.id] }.filter { $0.state == "syncing" }
        if !running.isEmpty {
            // Only a long wait is worth numbers, such as the first one of a mailbox.
            guard let long = running.compactMap(\.progress).first(where: { $0.total - $0.completed >= 100 }) else { return Text("正在收信…") }
            return Text("正在收信 \(long.completed) / \(long.total)")
        }
        guard let last else { return Text("还没有收过信") }
        return Self.ago(last, now: now)
    }

    /// When the mailbox that has waited the longest was up to date; `nil` if one has never been.
    /// The `failing` ones count only where there is no other.
    static func last(_ accounts: [Account], failing: Set<String> = []) -> Date? {
        let healthy = accounts.filter { !failing.contains($0.id) }
        let last = (healthy.isEmpty ? accounts : healthy).map { $0.lastSyncedAt ?? 0 }.min() ?? 0
        return last > 0 ? Date(ms: last) : nil
    }

    static func ago(_ date: Date, now: Date) -> Text {
        let minutes = Int(now.timeIntervalSince(date) / 60)
        if minutes < 1 { return Text("刚刚更新") }
        if minutes < 60 { return Text("\(minutes) 分钟前更新") }
        return Text("\(DateText.days(from: date, to: now) == 0 ? DateText.time(date) : DateText.full(date, now: now)) 更新")
    }
}

/// What keeps new mail from coming.
enum Trouble: Equatable {
    case offline
    case lockedOut(accountId: String)
    /// Changes the server did not take wait for the user's decision; trying again would skip them.
    case undecided(accountId: String)
    case failing(accountId: String, reason: String)

    /// Of the mailboxes on show; `isOne`: the user chose this one. `last` is what it was until now.
    static func now(
        in mailboxes: [String], isOne: Bool, lockedOut: Set<String>, statuses: [String: SyncStatusPayload], last: Trouble?
    ) -> Trouble? {
        if isOne, let id = mailboxes.first, lockedOut.contains(id) { return .lockedOut(accountId: id) }
        let others = mailboxes.filter { !lockedOut.contains($0) }.compactMap { statuses[$0] }
        if let status = others.first(where: \.needsReview) { return .undecided(accountId: status.accountId) }
        if let status = others.first(where: { ["error", "retrying"].contains($0.state) && !$0.detail.isEmpty }) {
            return .failing(accountId: status.accountId, reason: status.detail)
        }
        switch last {
        case .undecided(let id)?, .failing(let id, _)?:
            // While it is being tried again, the word stays instead of coming and going.
            return others.contains { $0.accountId == id && ["syncing", "writing"].contains($0.state) } ? last : nil
        case .offline?, .lockedOut?, nil:
            return nil
        }
    }
}

/// Why no new mail is coming, and what to do about it.
struct ListNotices: View {
    let app: AppModel
    let pull: PullToFetch
    /// What the notice says, also while it closes.
    @State private var shown: Trouble?
    @State private var isOpen: Bool

    init(app: AppModel, pull: PullToFetch) {
        self.app = app
        self.pull = pull
        let trouble = Self.trouble(app, last: nil)
        _shown = State(initialValue: trouble)
        _isOpen = State(initialValue: trouble != nil)
    }

    var body: some View {
        Unfolding(isOpen: isOpen) {
            if let shown { notice(shown).padding(.top, 8).padding(.bottom, 4) }
        }
        .task(id: trouble) {
            // A connection that is back a moment later is not worth a word.
            if case .failing? = trouble, trouble != last { try? await Task.sleep(for: .seconds(1.5)) }
            guard !Task.isCancelled else { return }
            if let trouble { shown = trouble }
            withAnimation(Motion.standard) { isOpen = trouble != nil }
        }
    }

    private var last: Trouble? { isOpen ? shown : nil }

    private var trouble: Trouble? { Self.trouble(app, last: last) }

    private static func trouble(_ app: AppModel, last: Trouble?) -> Trouble? {
        if app.isOffline { return .offline }
        let accounts = app.accounts.filter { app.scope == nil || $0.id == app.scope }
        return Trouble.now(
            in: accounts.map(\.id), isOne: app.scope != nil, lockedOut: Set(accounts.filter(app.isLockedOut).map(\.id)),
            statuses: app.syncStatuses, last: last
        )
    }

    @ViewBuilder private func notice(_ trouble: Trouble) -> some View {
        switch trouble {
        case .offline:
            Notice(icon: "wifi.slash", text: Text("没有网络，现在看到的是本机邮件"))
        case .lockedOut(let id):
            if let account = app.account(id) {
                Notice(icon: "key", text: Self.reason(account), isWarning: true, action: (
                    title: account.authMethod == .oauth ? "重新登录" : "更新密码", run: { app.router.present(.fixAccount(id: id)) }
                ))
            }
        case .undecided(let id):
            Notice(
                icon: "exclamationmark.triangle", text: Text(plain: "\(name(of: id))有操作待核对"), isWarning: true,
                action: (title: "去处理", run: { app.router.push(.settings(.account(id: id))) })
            )
        case .failing(let id, let reason):
            Notice(
                icon: "exclamationmark.triangle", text: Text(verbatim: "\(name(of: id)): \(CoreText.localized(reason))"), isWarning: true,
                action: (title: "重试", run: pull.startFromMenu)
            )
        }
    }

    private func name(of id: String) -> String { app.account(id).map(app.name) ?? "" }

    private static func reason(_ account: Account) -> Text {
        let isOAuth = account.authMethod == .oauth
        guard let last = account.lastSyncedAt.map({ DateText.full(Date(ms: $0)) }) else {
            return isOAuth ? Text("登录已经失效，现在收不到信") : Text("密码可能改过了，现在收不到信")
        }
        return isOAuth ? Text("登录已经失效，\(last) 起没有收信") : Text("密码可能改过了，\(last) 起没有收信")
    }
}
