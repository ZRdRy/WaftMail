import SwiftUI

/// The first page of the settings: the mailboxes, then every other page with what is chosen on it.
struct SettingsRootPage: View {
    @Environment(AppModel.self) private var app
    @Environment(\.barEdge) private var barEdge
    @State private var summary = AppModel.shared.router.memory(of: .settings(.root)) { SettingsSummary() }
    @State private var hasScrolled = false

    var body: some View {
        ScrollView {
            VStack(spacing: 0) {
                Text("设置")
                    .font(34, .bold)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 20)
                    .padding(.top, 2)
                    .padding(.bottom, 14)
                    .accessibilityAddTraits(.isHeader)
                    .background { ScrollFinder(summary.place) }
                CellGroup {
                    ForEach(app.accounts) { mailboxRow($0) }
                    if app.accounts.count > 1 { orderRow }
                    Button { app.router.present(.addMailbox(.providers)) } label: {
                        Cell(Text("添加邮箱").foregroundStyle(.brandText)) { CellIcon("plus") } trailing: {}
                    }
                    .buttonStyle(.cell)
                    .containerValue(\.cellInset, 58)
                }
                pages
            }
            .padding(.bottom, 10)
        }
        .onScrollGeometryChange(for: Bool.self) { $0.contentOffset.y + $0.contentInsets.top > 40 } action: { hasScrolled = $1 }
        .remembers(summary.place)
        .background { Color.group.ignoresSafeArea() }
        .navigationTitle(barEdge == nil ? "设置" : "")
        .toolbarTitleDisplayMode(.inline)
        .toolbar { if barEdge == nil { ToolbarItem(placement: .principal) { BarTitle(Text("设置"), isShown: hasScrolled) } } }
        .task { await summary.load(from: app) }
    }

    @ViewBuilder private var pages: some View {
        CellGroup {
            SettingsPageRow(Text("通用"), tile: TileIcon("slider.horizontal.3", Color(hex: 0x8a8f9c)), page: .general)
            SettingsPageRow(
                Text("通知"), value: summary.notifiable.map { $0 && app.settings.newMailNotifications ? Text("开") : Text("关") },
                tile: TileIcon("bell", Color(hex: 0xe5484d)), page: .notifications
            )
            SettingsPageRow(Text("滑动操作"), tile: TileIcon("arrow.left.and.right", Color(hex: 0x2f74f0)), page: .swipes)
            SettingsPageRow(
                Text("应用锁"), value: app.prefs.lock ? summary.owner.map { Text($0.name) } : Text("关"),
                tile: TileIcon(summary.owner == .touchID ? "touchid" : "faceid", Color(hex: 0x16a34a)), page: .lock
            )
        }
        CellGroup {
            SettingsPageRow(Text("阅读"), tile: TileIcon("book", Color(hex: 0xe08a0c)), page: .reading)
            SettingsPageRow(Text("撰写与签名"), tile: TileIcon("pencil.line", Color(hex: 0x2f74f0)), page: .writing)
            SettingsPageRow(Text(Words.translation), value: summary.engine, tile: TileIcon("translate", Color(hex: 0x0d9488)), page: .translation)
            SettingsPageRow(Text("AI 与安全"), value: summary.ai, tile: TileIcon("sparkles", Color(hex: 0x7c5ce0)), page: .ai)
        }
        CellGroup {
            SettingsPageRow(
                Text("联系人"), value: summary.contacts.map { Text("\($0) 位") },
                tile: TileIcon("person.crop.rectangle", Color(hex: 0x8a8f9c)), page: .contacts
            )
            SettingsPageRow(Text("备份与同步"), value: app.iCloud.isOn ? Text(verbatim: "iCloud") : summary.backup, tile: TileIcon("icloud.and.arrow.up", Color(hex: 0x2f9fe0)), page: .backup)
        }
        CellGroup {
            SettingsPageRow(
                Text("关于 Waft"), value: Text(verbatim: AboutPage.version), tile: TileIcon("info.circle", Color(hex: 0x8a8f9c)), page: .about
            )
        }
    }

    private func mailboxRow(_ account: Account) -> some View {
        Button { app.router.push(.settings(.account(id: account.id)), from: .settings(.root)) } label: {
            Cell(Text(verbatim: app.name(of: account)), detail: problem(of: account) ?? Text(verbatim: account.email)) {
                ProviderIcon(provider: account.provider, email: account.email)
            } trailing: {
                CellValue()
            }
        }
        .buttonStyle(.cell)
        .marked(app.router.standsBeside(.settings(.account(id: account.id))))
        .containerValue(\.cellInset, 58)
    }

    private var orderRow: some View {
        Button { app.router.push(.settings(.accountOrder), from: .settings(.root)) } label: {
            Cell(Text("邮箱顺序")) { CellIcon("arrow.up.arrow.down") } trailing: { CellValue() }
        }
        .buttonStyle(.cell)
        .marked(app.router.standsBeside(.settings(.accountOrder)))
        .containerValue(\.cellInset, 58)
    }

    /// What the user has to see to before the mailbox works again.
    private func problem(of account: Account) -> Text? {
        let status = app.syncStatuses[account.id]
        if account.needsReauth || status?.needsReauth == true {
            return (account.authMethod == .oauth ? Text("需重新登录") : Text("需更新密码")).foregroundStyle(.amber)
        }
        if status?.needsReview == true { return Text("有操作待核对").foregroundStyle(.amber) }
        return status?.state == "error" ? Text("收信失败").foregroundStyle(.amber) : nil
    }
}

/// What the first page says about the pages behind it.
@Observable private final class SettingsSummary {
    /// The system lets the app send notifications.
    private(set) var notifiable: Bool?
    private(set) var owner: OwnerCheck?
    private(set) var engine: Text?
    private(set) var ai: Text?
    private(set) var contacts: Int?
    private(set) var backup: Text?
    @ObservationIgnored let place = ScrollPlace()

    func load(from app: AppModel) async {
        async let access = NotificationAccess.current()
        async let owner = OwnerCheck.current()
        async let translation = app.core.translationConfig()
        async let assistant = app.core.aiConfig()
        async let people = ContactBook.count(in: app.core)
        async let webDav = app.core.webDavStatus()
        notifiable = await access == .allowed
        self.owner = await owner
        if let config = try? await translation { engine = Text(TranslationEngine.with(config.provider).name) }
        if let config = try? await assistant { ai = Self.text(for: config) }
        if let people = try? await people { contacts = people }
        if let status = try? await webDav { backup = status.url == nil ? Text("关") : Text(verbatim: "WebDAV") }
    }

    private static func text(for config: AiConfig) -> Text {
        guard config.enabled else { return Text("未开启") }
        return config.hasApiKey ? Text(AIService.with(config.providerPreset).name) : Text("还差密钥")
    }
}
