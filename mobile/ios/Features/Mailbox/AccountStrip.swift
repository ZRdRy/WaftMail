import SwiftUI

/// The mailboxes side by side: a tap shows only that one everywhere, a long press fetches its
/// mail or opens its settings.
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
                    .contentShape(.contextMenuPreview, .rect(cornerRadius: 22, style: .continuous))
                    .contextMenu { menu(account) }
                    .tint(.ink)
                }
                Button { app.router.present(.addMailbox(.providers)) } label: { AddTile() }
            }
            .buttonStyle(.pressable(0.94))
            .padding(.top, 16)
            .padding(.horizontal, 12)
            .padding(.bottom, 10)
        }
        .scrollIndicators(.hidden)
    }

    @ViewBuilder private func menu(_ account: Account) -> some View {
        if app.isLockedOut(account) {
            Button(account.authMethod == .oauth ? "重新登录…" : "更新密码…", systemImage: "key") { app.router.present(.fixAccount(id: account.id)) }
        }
        Button("立即收信", systemImage: "arrow.clockwise") { fetch(account) }
        Button("账号设置", systemImage: "slider.horizontal.3") { app.router.push(.settings(.account(id: account.id))) }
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

private struct AccountTile: View {
    var name: Text
    var provider: ProviderKind?
    var email = ""
    var count: Int
    var needsHelp = false
    var isOn: Bool

    private static let shape = RoundedRectangle(cornerRadius: 19, style: .continuous)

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
        .frame(width: 72)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("添加邮箱")
        .accessibilityAddTraits(.isButton)
    }
}
