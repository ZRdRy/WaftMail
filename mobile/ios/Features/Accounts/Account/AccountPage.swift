import SwiftUI

/// Settings › one mailbox: how it is called, what is kept of it, its servers, and removing it.
struct AccountPage: View {
    var accountId: String
    @Environment(AppModel.self) private var app
    /// The page stays as it is while it leaves with its mailbox.
    @State private var last: Account?

    var body: some View {
        let known = app.account(accountId)
        content(of: known ?? last).onChange(of: known, initial: true) { if let known { last = known } }
    }

    @ViewBuilder private func content(of account: Account?) -> some View {
        if let account {
            AccountFrame(Text(verbatim: app.name(of: account))) {
                AccountHead(account: account)
                ReceivingGroup(account: account)
                // Seldom there, and then it is what the user came for.
                ReviewGroup(account: account)
                IdentityGroup(account: account)
                MailGroup(account: account)
                ServerGroup(account: account)
                StorageGroup(account: account)
                RemovalGroup(account: account)
            }
        } else {
            Color.group.ignoresSafeArea()
        }
    }
}

extension Account {
    /// How mail comes and goes, for whoever knows the words.
    var connectionName: String {
        if authMethod == .oauth { return String(localized: "\(MailService.of(provider).webAccount) 登录") }
        let incoming = serverConfig.pop3 == nil ? "IMAP" : "POP3"
        return serverConfig.receivesOnly ? String(localized: "\(incoming)，只收信") : "\(incoming) + SMTP"
    }

    func needsLogin(in app: AppModel) -> Bool { needsReauth || app.syncStatuses[id]?.needsReauth == true }
}

private struct AccountHead: View {
    var account: Account

    var body: some View {
        CellGroup {
            VStack(spacing: 0) {
                LogoTile(provider: account.provider, email: account.email, size: 58, isRaised: false).padding(.bottom, 13)
                Text(verbatim: account.email).font(19, .semibold).lineLimit(1).truncationMode(.middle).minimumScaleFactor(0.7).textSelection(.enabled)
                Group {
                    if account.provider == .customImap {
                        Text(verbatim: account.connectionName)
                    } else {
                        Text(verbatim: "\(String(localized: MailService.of(account.provider).name)) · \(account.connectionName)")
                    }
                }
                .font(14)
                .foregroundStyle(.ink3)
                .padding(.top, 6)
            }
            .frame(maxWidth: .infinity)
            .padding(.horizontal, 16)
            .padding(.top, 22)
            .padding(.bottom, 20)
            .accessibilityElement(children: .combine)
        }
    }
}

/// When mail last came in, or what keeps it from coming.
private struct ReceivingGroup: View {
    var account: Account
    @Environment(AppModel.self) private var app

    var body: some View {
        let status = app.syncStatuses[account.id]
        if account.needsLogin(in: app) {
            let isWeb = account.authMethod == .oauth
            CellGroup(footer: isWeb
                ? Text("登录已经过期。重新登录后会自动补收这段时间的邮件。")
                : Text("密码或授权码可能改过了。更新后会自动补收这段时间的邮件。")
            ) {
                Button { app.router.present(.fixAccount(id: account.id)) } label: {
                    Cell(Text(isWeb ? "重新登录" : "更新密码").foregroundStyle(.brandText))
                }
                .buttonStyle(.cell)
            }
        } else {
            let isReceiving = status?.state == "syncing" || status?.state == "writing"
            CellGroup {
                Cell(Text("上次收信")) { CellValue(isReceiving ? progress(status) : last, mark: .none) }
                if let status, !isReceiving, !status.needsReview, ["error", "retrying"].contains(status.state), !status.detail.isEmpty {
                    Text(CoreText.localized(status.detail))
                        .font(14).foregroundStyle(.amber)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 16)
                        .padding(.vertical, 12)
                }
                Button(action: receive) { Cell(Text("立即收信").foregroundStyle(isReceiving ? .ink4 : .brandText)) }
                    .buttonStyle(.cell)
                    .disabled(isReceiving)
            }
        }
    }

    private var last: Text {
        guard let date = account.lastSyncedAt.map(Date.init(ms:)) else { return Text("还没有收过") }
        return -date.timeIntervalSinceNow < 60 ? Text("刚刚") : Text(verbatim: DateText.full(date))
    }

    private func progress(_ status: SyncStatusPayload?) -> Text {
        guard let progress = status?.progress, progress.total > 0 else { return Text("正在收信…") }
        return Text("正在收信 \(progress.completed) / \(progress.total)")
    }

    private func receive() {
        app.attempt {
            let count = try await app.core.sync(accountId: account.id)
            await app.reload()
            app.mailChanged()
            let name = app.name(of: account)
            app.toasts.show(count > 0 ? "\(name) · 收到 \(count) 封新邮件" : "\(name) · 已是最新", icon: "arrow.clockwise")
        }
    }
}

/// How far back mail is kept, which is one choice for all mailboxes, and whether this one sends.
private struct MailGroup: View {
    var account: Account
    @Environment(AppModel.self) private var app

    var body: some View {
        let range = MailRange(days: app.settings.syncWindowDays)
        CellGroup(
            Text("邮件"),
            footer: app.accounts.count > 1 ? Text("保留多久对所有邮箱都一样，已经下载的邮件会保留。") : Text("已经下载的邮件会保留。")
        ) {
            MenuCell(Text("保留多久的邮件"), value: Text(range.name)) {
                Picker(selection: Binding { range } set: { choose($0) }) {
                    ForEach(MailRange.choices(saved: range.days)) { Text($0.name).tag($0) }
                } label: {
                    Text("保留多久的邮件")
                }
                .pickerStyle(.inline)
                .labelsHidden()
            }
            if account.authMethod == .password { ReceiveOnlyCell(account: account) }
        }
    }

    private func choose(_ range: MailRange) {
        let before = app.settings.syncWindowDays
        guard range.days != before else { return }
        app.updateSettings { $0.syncWindowDays = range.days }
        // A longer range has older mail to fetch, now rather than at the next sync.
        if (range.days ?? .max) > (before ?? .max) { Task { try? await app.core.sync(accountId: nil) } }
    }
}

/// Removing the mailbox from this phone, once it is clear what goes with it.
private struct RemovalGroup: View {
    var account: Account
    @Environment(AppModel.self) private var app
    /// A sync that is running has to come to its end first.
    @State private var isRemoving = false

    var body: some View {
        CellGroup {
            Button(action: ask) {
                Cell(Text(isRemoving ? "正在移除…" : "移除这个邮箱").foregroundStyle(.danger)) { if isRemoving { ProgressView() } }
            }
            .buttonStyle(.cell)
            .disabled(isRemoving)
        }
    }

    private func ask() {
        app.attempt {
            let lost = try await app.core.removalCounts(account.id)
            app.toasts.ask(Question(
                title: "移除 \(app.name(of: account))？", text: "\(Self.warning(lost, isShared: app.iCloud.isOn))", confirm: "移除", isDestructive: true, run: remove
            ))
        }
    }

    private static func warning(_ lost: [Int], isShared: Bool) -> String {
        func count(_ index: Int) -> Int { index < lost.count ? lost[index] : 0 }
        var sentences = [
            count(0) > 0
                ? String(localized: "会清除这台手机上的邮件、\(count(0)) 封草稿和缓存。")
                : String(localized: "会清除这台手机上的邮件和缓存。"),
        ]
        if count(1) > 0 { sentences.append(String(localized: "\(count(1)) 封待发送的邮件不会再发出。")) }
        if count(2) > 0 { sentences.append(String(localized: "\(count(2)) 项改动还没有同步到服务器，也会一起清除。")) }
        sentences.append(isShared ? String(localized: "服务器上的邮件和其他设备都不受影响。") : String(localized: "服务器上的邮件不受影响。"))
        return sentences.asOneText()
    }

    private func remove() {
        let name = app.name(of: account), isLast = app.accounts.count == 1
        isRemoving = true
        app.attempt {
            defer { isRemoving = false }
            try await app.core.removeAccount(account.id)
            // The welcome page is below all sheets.
            if isLast { app.router.dismissAll() } else { app.router.closeAll(.settings(.account(id: account.id))) }
            app.prefs.notifyScopes[account.id] = nil
            if app.prefs.defaultFrom == account.id { app.prefs.defaultFrom = nil }
            await app.reload()
            app.mailChanged()
            guard isLast else { return app.toasts.show("已移除 \(name)", icon: "trash") }
            // The welcome page comes down over this one, and says enough.
            try? await Task.sleep(for: .seconds(1))
            app.router.path = [.list(.inbox)]
        }
    }
}
