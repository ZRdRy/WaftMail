import SwiftUI

/// The mailboxes side by side: a tap shows only that one everywhere, a long press fetches its
/// mail or opens its settings. Held and moved, one goes to another place.
struct AccountStrip: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        ScrollView(.horizontal) {
            HStack(alignment: .top, spacing: 4) {
                Button { show(nil) } label: {
                    AccountTile(name: Text("全部"), count: app.unread(in: nil), isOn: app.scope == nil)
                }
                ForEach(app.accounts) { account in
                    Button { show(account.id) } label: {
                        AccountTile(
                            name: Text(verbatim: app.name(of: account)), provider: account.provider, email: account.email,
                            count: account.unreadCount, needsHelp: app.isLockedOut(account), isOn: app.scope == account.id
                        )
                    }
                    // Round enough, and no more than leaves the badge at the corner whole.
                    .contentShape([.contextMenuPreview, .dragPreview], .rect(cornerRadius: 14, style: .continuous))
                    .contextMenu { menu(account) }
                    .tint(.ink)
                }
                .movable
                Button { app.router.present(.addMailbox(.providers)) } label: { AddTile() }
            }
            .buttonStyle(.pressable(0.94))
            .padding(.top, 16 - AccountTile.margins.top)
            .padding(.horizontal, 12)
            .padding(.bottom, 10 - AccountTile.margins.bottom)
            .arranges(app)
        }
        .scrollIndicators(.hidden)
    }

    @ViewBuilder private func menu(_ account: Account) -> some View {
        if app.isLockedOut(account) {
            Button(account.authMethod == .oauth ? "重新登录…" : "更新密码…", systemImage: "key") { app.router.present(.fixAccount(id: account.id)) }
        }
        Button("立即收信", systemImage: "arrow.clockwise") { fetch(account) }
        Button("账号设置", systemImage: "slider.horizontal.3") { app.router.push(.settings(.account(id: account.id))) }
        if app.accounts.count > 1 {
            Button("邮箱顺序", systemImage: "arrow.up.arrow.down") { app.router.push(.settings(.accountOrder)) }
        }
    }

    private func show(_ id: String?) {
        Haptic.tick()
        withAnimation(Motion.quick) { app.scope = id }
    }

    private func fetch(_ account: Account) {
        let name = app.name(of: account)
        app.attempt {
            let count = try await app.core.sync(accountId: account.id)
            await app.reload()
            app.mailChanged()
            app.toasts.show(count > 0 ? "\(name) · 收到 \(count) 封新邮件" : "\(name) · 已是最新", icon: "arrow.clockwise")
        }
    }
}

private extension DynamicViewContent {
    /// On an older system the order is only changed on its page in the settings.
    @ViewBuilder var movable: some View { if #available(iOS 27, *) { reorderable() } else { self } }
}

private extension View {
    @ViewBuilder func arranges(_ app: AppModel) -> some View {
        if #available(iOS 27, *) {
            reorderContainer(for: Account.self, isEnabled: app.accounts.count > 1) { change in
                let next: String? = if case .before(let id) = change.destination.position { id } else { nil }
                app.arrangeAccounts(app.accounts.map(\.id).moved(change.sources, before: next))
            }
        } else {
            self
        }
    }
}

nonisolated extension [String] {
    /// With `ids` taken out and put down in front of `next`, or at the end.
    func moved(_ ids: [String], before next: String?) -> [String] {
        var rest = filter { !ids.contains($0) }
        rest.insert(contentsOf: ids, at: next.flatMap(rest.firstIndex) ?? rest.endIndex)
        return rest
    }
}

private struct AccountTile: View {
    var name: Text
    var provider: ProviderKind?
    var email = ""
    var count: Int
    var needsHelp = false
    var isOn: Bool

    private static let shape = RoundedRectangle(cornerRadius: 19, style: .continuous)
    /// What the badge stands out above the icon, and a little below the name. Both are part of the
    /// tile, for the picture of it that follows the finger.
    static let margins = EdgeInsets(top: 9, leading: 0, bottom: 5, trailing: 0)

    var body: some View {
        VStack(spacing: 7) {
            icon
                .compositingGroup()
                .shadow(color: Color(hex: 0x183060, opacity: 0.1), radius: 5, y: 4)
                .overlay { Self.shape.inset(by: -1.25).stroke(Color.brand, lineWidth: 2.5).opacity(isOn ? 1 : 0) }
                .overlay(alignment: .topTrailing) { badge.fixedSize().offset(x: 6, y: -6) }
            name
                .font(13, isOn ? .semibold : .regular)
                .foregroundStyle(isOn ? .ink : .ink2)
                .lineLimit(1)
        }
        .padding(Self.margins)
        .frame(width: 72)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(name)
        .accessibilityValue(needsHelp ? Text("需要更新密码") : count > 0 ? Text("\(count) 封未读") : Text(verbatim: ""))
        .accessibilityAddTraits(isOn ? [.isButton, .isSelected] : .isButton)
    }

    @ViewBuilder private var icon: some View {
        if let provider {
            ProviderIcon(provider: provider, email: email, size: 54, radius: 19)
        } else {
            Image(systemName: "square.stack")
                .font(.system(size: 23))
                .foregroundStyle(.brand)
                .frame(width: 54, height: 54)
                .background(.card, in: Self.shape)
                .overlay { Self.shape.strokeBorder(Color.hairline, lineWidth: 0.5) }
        }
    }

    @ViewBuilder private var badge: some View {
        if needsHelp || count > 0 {
            (needsHelp ? Text(verbatim: "!") : Text(count, format: .number))
                .font(.system(size: 12.5, weight: .semibold))
                .monospacedDigit()
                .foregroundStyle(.white)
                .padding(.horizontal, 6)
                .frame(minWidth: 21, minHeight: 21)
                .background(needsHelp ? .amber : .brand, in: .capsule)
                .padding(2.5)
                .background(.group, in: .capsule)
                .padding(-2.5)
        }
    }
}

private struct AddTile: View {
    var body: some View {
        VStack(spacing: 7) {
            Image(systemName: "plus")
                .font(.system(size: 22))
                .foregroundStyle(.ink3)
                .frame(width: 54, height: 54)
                .overlay { RoundedRectangle(cornerRadius: 19, style: .continuous).strokeBorder(Color.hairline, lineWidth: 1) }
            Text("添加").font(13).foregroundStyle(.ink2).lineLimit(1)
        }
        .padding(AccountTile.margins)
        .frame(width: 72)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("添加邮箱")
        .accessibilityAddTraits(.isButton)
    }
}
