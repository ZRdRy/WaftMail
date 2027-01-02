import SwiftUI

/// The version, where the code is, what Waft keeps on the phone, and who gets to see it.
struct AboutPage: View {
    @Environment(AppModel.self) private var app
    @Environment(\.openURL) private var openURL
    @State private var storage: Storage?
    @State private var isClearing = false

    static let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""

    var body: some View {
        SettingsFrame("关于") {
            CellGroup {
                VStack(spacing: 3) {
                    Image("Logo").resizable().scaledToFit().frame(width: 76, height: 76).padding(.bottom, 9)
                    Text(verbatim: "Waft").font(19, .bold)
                    Text("让邮件轻一点").font(14).foregroundStyle(.ink3)
                    Text("版本 \(Self.version)").font(14).foregroundStyle(.ink3)
                }
                .frame(maxWidth: .infinity)
                .padding(EdgeInsets(top: 22, leading: 16, bottom: 18, trailing: 16))
                .accessibilityElement(children: .combine)
            }
            CellGroup {
                SettingsActionRow(Text("更新说明")) { app.router.present(.releaseNotes) }
                SettingsActionRow(Text("在 GitHub 上查看源代码")) {
                    if let url = URL(string: "https://github.com/peng2132/WaftMail") { openURL(url) }
                }
            }
            CellGroup(footer: privacy) {
                Cell(Text("本机邮件"), detail: storage.map { Text("\($0.messages) 封") } ?? Text(verbatim: " ")) {
                    CellValue(storage.map { Text(verbatim: Self.size($0.bytes)) }, mark: .none)
                }
                .accessibilityElement(children: .combine)
                SettingsActionRow(Text("清理附件缓存"), action: clear) { if isClearing { ProgressView() } }
                    .disabled(isClearing || storage?.clearable.isEmpty != false)
            }
        }
        .task(id: app.mailRevision) { await load() }
    }

    private var privacy: Text {
        Text("""
            下载的邮件、密码和密钥只存在这台手机上，草稿还会同步到你的邮箱。打开 iCloud 同步后，密码和密钥会加密存进你自己的 iCloud。Waft 没有自己的服务器，也不收集使用数据。更新通过 App Store 进行。
            你开启的 AI、翻译和自动分拣，会把要处理的内容发给你选的那家服务。
            """)
    }

    // MARK: Storage

    /// What the mail on the phone takes up.
    private struct Storage {
        var messages: Int
        var bytes: Int
        /// The mailboxes whose attachments can be fetched from the server again.
        var clearable: [String]
    }

    private static func size(_ bytes: Int) -> String { Int64(bytes).formatted(.byteCount(style: .file)) }

    private func load() async {
        guard let kept = try? await app.core.cacheStats(), kept.count == 2 else { return }
        var storage = Storage(messages: kept[0], bytes: kept[1], clearable: [])
        for account in app.accounts {
            guard let info = try? await app.core.storageInfo(account.id) else { continue }
            storage.bytes += info.attachmentBytes
            if info.canClear, info.attachmentBytes > 0 { storage.clearable.append(account.id) }
        }
        if !Task.isCancelled { self.storage = storage }
    }

    private func clear() {
        guard let mailboxes = storage?.clearable else { return }
        isClearing = true
        app.attempt {
            defer { isClearing = false }
            var freed = 0
            for mailbox in mailboxes { freed += try await app.core.clearStorage(mailbox, olderBodies: false).reclaimedBytes }
            await load()
            app.toasts.show("已释放 \(Self.size(freed))", icon: "internaldrive")
        }
    }
}
