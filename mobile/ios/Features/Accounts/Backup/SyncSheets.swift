import SwiftUI

nonisolated extension WebDavCertificate: Identifiable {
    var id: String { fingerprint }
}

/// A device at home shows a certificate it made for itself. Only its owner can say whether it is
/// the right one.
struct CertificateSheet: View {
    var certificate: WebDavCertificate
    var trust: (WebDavCertificate) -> Void

    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(Text("确认这台设备的证书"))
            Text(plain: "\(certificate.host) 使用自己签发的证书，Waft 无法自动核实。如果这是你自己的 NAS，信任后 Waft 只接受这一张证书；证书一变就停止同步。")
                .font(15).foregroundStyle(.ink2).lineSpacing(3)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 24)
                .padding(.bottom, 16)
            CellGroup(footer: Text("和 NAS 管理页面上显示的 SHA-256 指纹对一下，一样再信任。")) {
                if let name = certificate.name { Cell(Text("名称")) { CellValue(Text(verbatim: name), mark: .none) } }
                if let expires = certificate.expires {
                    Cell(Text("有效期至")) { CellValue(Text(verbatim: DateText.day(Date(ms: expires))), mark: .none) }
                }
                VStack(alignment: .leading, spacing: 5) {
                    Text("指纹").font(17)
                    Text(verbatim: fingerprint).font(13, design: .monospaced).foregroundStyle(.ink2).lineSpacing(3).textSelection(.enabled)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .accessibilityElement(children: .combine)
            }
            SheetFooter {
                Button("信任并连接") { trust(certificate) }.buttonStyle(.wide())
            }
        }
        .fittedSheet()
    }

    /// In pairs, as certificates are shown everywhere.
    private var fingerprint: String {
        let digits = Array(certificate.fingerprint.uppercased())
        return stride(from: 0, to: digits.count, by: 2).map { String(digits[$0..<min($0 + 2, digits.count)]) }.joined(separator: " ")
    }
}

/// What syncing is about to change, and which version to keep where two devices disagree.
struct SyncPlanSheet: View {
    var model: BackupModel
    /// As it was found; the choices are in the model.
    var plan: BackupModel.Plan

    var body: some View {
        let plan = model.plan ?? plan
        VStack(spacing: 0) {
            SheetHeader(Text("同步预览"))
            ScrollView {
                VStack(spacing: 0) {
                    if plan.preview.items.isEmpty {
                        BlankState(Text("两边已经一致"), detail: Text("以后名称、分组和服务器有改动，会自动同步。"), isSmall: true)
                    }
                    if !plan.conflicts.isEmpty {
                        Text("下面的邮箱在两台设备上都改过，选一个要保留的。")
                            .font(15).foregroundStyle(.ink2)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, 32)
                            .padding(.bottom, 14)
                    }
                    ForEach(plan.conflicts) { item in
                        ConflictGroup(item: item, choice: plan.choices[item.id]) { choice in
                            Haptic.tick()
                            withAnimation(Motion.quick) { model.plan?.choices[item.id] = choice }
                        }
                    }
                    group(Text("添加到这台手机"), plan.items(.import), footer: Text("添加后要登录一次才能收信。"))
                    group(Text("存到网盘"), plan.items(.upload))
                    group(Text("更新资料"), plan.items(.update))
                    group(Text("不再同步"), plan.items(.stopSharing), footer: Text("这台手机上的邮箱和邮件都会保留。"))
                }
                .padding(.top, 4)
            }
            SheetFooter {
                Button { model.apply(plan) } label: { BusyLabel(title(plan), busy: Text("正在同步…"), isBusy: model.work == .applying) }
                    .buttonStyle(.wide())
                    .disabled(plan.undecided > 0 || model.work != nil)
            }
        }
        .sheetStyle()
        .interactiveDismissDisabled(model.work == .applying)
    }

    private func title(_ plan: BackupModel.Plan) -> Text {
        plan.undecided > 0 ? Text("还有 \(plan.undecided) 个邮箱没有选") : plan.isFirst ? Text("开始同步") : Text("应用同步")
    }

    @ViewBuilder private func group(_ header: Text, _ items: [WebDavPreviewItem], footer: Text? = nil) -> some View {
        if !items.isEmpty {
            CellGroup(header, footer: footer) {
                ForEach(items) { item in
                    Cell(Text(verbatim: item.email), detail: item.keepLocalServer ? Text("收发服务器保留这台手机上的") : nil)
                }
            }
        }
    }
}

/// One mailbox two devices disagree about.
private struct ConflictGroup: View {
    var item: WebDavPreviewItem
    var choice: WebDavChoice?
    var choose: (WebDavChoice) -> Void

    var body: some View {
        CellGroup(Text(verbatim: item.email)) {
            side(.local, item.local, besides: item.cloud)
            side(.cloud, item.cloud, besides: item.local)
        }
    }

    private func side(_ side: WebDavChoice, _ version: WebDavVersion?, besides other: WebDavVersion?) -> some View {
        Button { choose(side) } label: {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 4) {
                    Text(side == .local ? "保留这台手机的" : "保留网盘里的").font(17)
                    if let version {
                        ForEach(version.differences(from: other), id: \.label.key) { line in
                            HStack(alignment: .firstTextBaseline, spacing: 8) {
                                Text(line.label).foregroundStyle(.ink3)
                                if let color = line.color {
                                    Circle().fill(color).frame(width: 11, height: 11)
                                } else {
                                    Text(verbatim: line.value).foregroundStyle(.ink2)
                                }
                            }
                            .font(14)
                        }
                    } else {
                        Text(side == .local ? "这台手机上已经移除了它，选这个就不再同步。" : "另一台设备已经不再同步它，选这个就不再同步。")
                            .font(14).foregroundStyle(.ink3)
                    }
                }
                .multilineTextAlignment(.leading)
                Spacer(minLength: 0)
                Image(systemName: choice == side ? "checkmark.circle.fill" : "circle")
                    .font(.system(size: 22))
                    .foregroundStyle(choice == side ? .brand : .ink4)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .contentShape(.rect)
        }
        .buttonStyle(.cell)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(choice == side ? .isSelected : [])
    }
}

private extension WebDavVersion {
    struct Line {
        var label: LocalizedStringResource
        var value = ""
        var color: Color?
    }

    /// What this version has another way than `other`, or what describes it best without another.
    func differences(from other: WebDavVersion?) -> [Line] {
        let none = String(localized: "无")
        func text(_ label: LocalizedStringResource, _ path: KeyPath<WebDavVersion, String>) -> Line? {
            guard self[keyPath: path] != other?[keyPath: path], other != nil || !self[keyPath: path].isEmpty else { return nil }
            return Line(label: label, value: self[keyPath: path].isEmpty ? none : self[keyPath: path])
        }
        func server(_ label: LocalizedStringResource, _ path: KeyPath<WebDavVersion, String?>) -> Line? {
            guard self[keyPath: path] != other?[keyPath: path] else { return nil }
            return Line(label: label, value: self[keyPath: path] ?? none)
        }
        return [
            text("名称", \.alias), text("发件人", \.displayName), text("分组", \.group), server("收信", \.incoming), server("发信", \.outgoing),
            text("签名", \.signature),
            other != nil && color.lowercased() != other?.color.lowercased() ? Line(label: "颜色", color: Color(css: color) ?? .ink4) : nil,
        ].compactMap { $0 }
    }
}
