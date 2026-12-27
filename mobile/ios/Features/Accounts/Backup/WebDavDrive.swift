import SwiftUI

/// The drives the mailboxes' set-up can be kept on.
enum WebDavDrive: CaseIterable, Hashable {
    case nutstore, synology, other

    var name: LocalizedStringResource {
        switch self {
        case .nutstore: "坚果云"
        case .synology: "群晖 NAS"
        case .other: "其他"
        }
    }

    /// The address of the folder, where it is the same for everyone.
    var folder: String { self == .nutstore ? "https://dav.jianguoyun.com/dav/WaftMail/" : "" }

    var folderPrompt: String {
        self == .synology ? "https://nas.example.com:5006/WaftMail/" : "https://dav.example.com/WaftMail/"
    }

    var userPrompt: LocalizedStringResource {
        switch self {
        case .nutstore: "坚果云的登录邮箱"
        case .synology: "DSM 的用户名"
        case .other: "网盘的用户名"
        }
    }

    var passwordLabel: LocalizedStringResource { self == .synology ? "密码" : "应用密码" }

    /// What has to be done on the drive first.
    var preparation: LocalizedStringResource {
        switch self {
        case .nutstore: "先在坚果云里新建一个叫 WaftMail 的文件夹，再到“账户信息 › 安全选项”里添加应用密码。"
        case .synology: "先在 NAS 上安装 WebDAV Server 并打开 HTTPS，再新建一个叫 WaftMail 的共享文件夹。"
        case .other: "先在网盘里新建一个只有你能看到的文件夹，例如 WaftMail，把它的 WebDAV 地址填在这里。"
        }
    }

    var guide: URL? {
        switch self {
        case .nutstore: URL(string: "https://help.jianguoyun.com/?p=2064")
        case .synology: URL(string: "https://kb.synology.com/zh-cn/DSM/tutorial/How_to_access_files_on_Synology_NAS_with_WebDAV")
        case .other: nil
        }
    }
}

/// What connecting to a drive asks for.
struct WebDavForm: Equatable {
    static let shortestPassphrase = 12

    var drive = WebDavDrive.nutstore {
        didSet { if folder.isEmpty || folder == oldValue.folder { folder = drive.folder } }
    }
    var folder = WebDavDrive.nutstore.folder
    var user = ""
    var password = ""
    /// Seals the set-up. Every device needs the same one.
    var passphrase = ""

    /// The first field that still needs something.
    var missingField: EntryField? {
        if address.isEmpty { return .folder }
        if user.trimmingCharacters(in: .whitespaces).isEmpty { return .user }
        if password.isEmpty { return .webPassword }
        return passphrase.count < Self.shortestPassphrase || passphrase == password ? .passphrase : nil
    }

    /// Something was typed that a careless swipe should not throw away.
    var hasInput: Bool { !user.isEmpty || !password.isEmpty || !passphrase.isEmpty }

    /// The folder's address. Nobody types "https://" by hand.
    var address: String {
        let typed = folder.trimmingCharacters(in: .whitespacesAndNewlines)
        return typed.isEmpty || typed.contains("://") ? typed : "https://\(typed)"
    }

    /// `certificate`: the fingerprint of the one the user trusts.
    func setup(trusting certificate: String?) -> WebDavSetup {
        WebDavSetup(
            url: address, username: user.trimmingCharacters(in: .whitespaces), password: password, passphrase: passphrase,
            certificate: certificate
        )
    }
}

extension ConnectionIssue {
    /// Reads why the drive at `address` or the backup on it did not work. `isConnected`: it did
    /// before, so what was filled in then has changed since.
    init(webDav error: any Error, at address: String = "", isConnected: Bool = false, isOffline: Bool) {
        let message = (error as? CoreError)?.message ?? error.localizedDescription
        let isAtHome = HomeNetwork.contains(address: address)
        func says(_ words: String...) -> Bool { words.contains { message.contains($0) } }

        if isOffline {
            self.init(title: "手机没有联网", advice: "连上网络后再试一次，填好的内容都还在。")
        } else if says("访问本地网络") {
            self.init(
                title: "iOS 没有允许访问本地网络", advice: "这台设备在你自己的网络里。到系统设置里为 Waft 打开“本地网络”，再回来连接一次。",
                remedy: .openSettings
            )
        } else if says("登录失败或没有文件夹权限") {
            let advice: LocalizedStringResource = if isConnected {
                "密码可能改过了。先关掉上面的同步，再用新密码连接一次，邮箱和备份都还在。"
            } else if address.contains("jianguoyun.com") {
                "这里要填在坚果云里专门生成的应用密码，不是登录密码。也看看这个账号能不能读写这个文件夹。"
            } else {
                "核对一下，有的网盘要用专门生成的应用密码。也看看这个账号能不能读写这个文件夹。"
            }
            self.init(title: "网盘没有接受用户名或密码", advice: advice)
        } else if says("文件夹不存在") {
            self.init(title: "网盘里没有这个文件夹", advice: "先在网盘里新建它，再回来连接。地址里的大小写要和文件夹名一致。")
        } else if says("未提供可用的 WebDAV 文件夹", "地址发生跳转", "WebDAV 地址无效", "请输入 HTTPS") {
            self.init(title: "这个地址不是 WebDAV 文件夹", advice: "\(CoreText.localized(message))")
        } else if says("无法读取这台设备的证书") || (isAtHome && says("无法连接 WebDAV")) {
            self.init(
                title: "连不上这台设备", advice: "手机要和它在同一个网络里，并且在系统设置里允许 Waft 访问本地网络。再核对一下地址和端口。", remedy: .openSettings
            )
        } else if says("无法连接 WebDAV") {
            self.init(title: "连不上网盘", advice: "核对一下地址和网络，再试一次。")
        } else if says("同步密码错误") {
            self.init(
                title: "同步密码不对",
                advice: isConnected
                    ? "另一台设备可能换过同步密码。先关掉上面的同步，再用新的同步密码连接一次。"
                    : "这个文件夹里已经有一份备份，要用当初设置的同步密码才能打开。"
            )
        } else if says("恢复密钥格式无效", "恢复密钥错误") {
            self.init(title: "恢复密钥不对", advice: "它以 wv1- 开头，在第一次备份登录时生成。整段粘贴过来再试。")
        } else if says("未找到邮箱凭据备份") {
            self.init(title: "网盘里没有登录备份", advice: "先在另一台设备上打开“一起备份邮箱登录”。也可以逐个输入密码登录。")
        } else if says("预览已过期") {
            self.init(title: "等得太久了", advice: "刚才的预览已经过期，再来一次就好。")
        } else if says("请重新预览") {
            self.init(title: "刚刚又有了改动", advice: "这台手机或网盘里的配置变了，再来一次就能看到最新的。")
        } else if says("另一台设备正在更新") {
            self.init(title: "另一台设备正在更新备份", advice: "等它完成后再试一次。")
        } else {
            self.init(title: "没有完成", advice: "\(CoreText.localized(message))")
        }
    }
}
