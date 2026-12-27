import SwiftUI

/// The model that sorts the inbox: the part of the AI page about it.
struct SortingGroup: View {
    @Bindable var setup: SortingSetup
    private let status = SortingStatus.shared
    @FocusState private var focus: Field?

    private enum Field { case key, address, model }

    var body: some View {
        CellGroup(Text("自动分拣"), footer: footer) {
            ToggleCell(Text("启用决策模型"), detail: statusLine, isOn: Binding { setup.isOn } set: { setup.turn($0) })
            if setup.isOn {
                if isReady, let error = status.error { problem(error) }
                SettingsMenuRow(
                    Text("服务"), choices: SortingService.all.map { SettingsChoice($0.id, Text($0.name)) },
                    selection: Binding { setup.service.id } set: { setup.choose($0) }
                )
                fields
                ServiceCheckRows(Text("测试连接"), setup: setup)
                ToggleCell(Text("找出待回复的邮件"), isOn: wants(.reply))
                ToggleCell(Text("按类别归类"), isOn: wants(.categories))
                ToggleCell(Text("发送前检查有没有漏附件"), detail: Text("会把草稿的主题和正文发给决策模型"), isOn: wants(.sendCheck))
                ToggleCell(Text("提示可疑邮件"), detail: Text("风险等级仍由本机规则判断"), isOn: wants(.phishing))
                backfill
            }
        }
        .animation(Motion.standard, value: setup.isOn)
        .animation(Motion.standard, value: setup.service.id)
        .animation(Motion.standard, value: setup.check)
        .animation(Motion.standard, value: setup.hasKey)
        .animation(Motion.standard, value: status.error)
        .onChange(of: focus) { before, _ in if before != nil { setup.commit() } }
        .task { await status.load() }
    }

    private var footer: Text {
        let purpose = Text("用一个又快又省的小模型分拣收件箱，和上面的 AI 模型各自独立。")
        guard setup.isOn else { return purpose }
        let privacy = Text("收到的邮件只发送发件人名称和域名、脱敏后的主题与正文摘录、链接域名；本机规则能判断的邮件不会发送。服务出错时这些功能会跳过，不影响收发邮件。")
        return Text("\(purpose)\n\(privacy)")
    }

    @ViewBuilder private var fields: some View {
        if setup.service.takesAddress {
            SettingsFieldRow(
                setup.service.id == "aliyun" ? Text("API Host") : Text("地址"), text: $setup.fields.address,
                prompt: setup.service.id == "aliyun" ? Text("或业务空间 ID（llm- 开头）") : Text(verbatim: "https://"), kind: .address
            )
            .focused($focus, equals: .address)
        }
        SettingsFieldRow(Text("模型"), text: $setup.fields.model, prompt: Text("模型名称")).focused($focus, equals: .model)
        if setup.service.id == "custom" {
            SettingsMenuRow(Text("接口类型"), choices: [
                SettingsChoice("chat", Text("对话模型")), SettingsChoice("systemone", Text("决策模型接口")),
            ], selection: Binding { setup.fields.interface } set: { setup.speak($0) })
        }
        ServiceKeyRows(setup: setup, source: setup.service.keys).focused($focus, equals: .key)
    }

    private func wants(_ feature: SortingSetup.Feature) -> Binding<Bool> {
        Binding { setup.features.contains(feature) } set: { setup.want(feature, $0) }
    }

    // MARK: Working

    private var isReady: Bool { setup.isOn && setup.missing == nil && setup.hasKey }

    private var statusLine: Text? {
        guard isReady, status.error == nil else { return nil }
        if status.isWorking { return Text("正在分拣新邮件…") }
        guard let at = status.sortedAt else { return Text("已就绪，新邮件会自动分拣") }
        return Text("\(DateText.time(at)) 分拣了 \(status.sorted) 封新邮件")
    }

    @ViewBuilder private func problem(_ error: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("分拣已暂停").font(15, .semibold).foregroundStyle(.danger)
            Text(verbatim: error).font(15)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .accessibilityElement(children: .combine)
        SettingsActionRow(Text("重新分拣"), action: status.retry) { if status.isRetrying { ProgressView() } }.disabled(status.isRetrying)
    }

    private var backfill: some View {
        SettingsActionRow(status.isBackfilling ? Text("停止补分拣") : Text("补分拣最近 300 封"), action: status.toggleBackfill) {
            if status.isBackfilling { ProgressView() }
        }
        .disabled(!isReady || setup.features.isDisjoint(with: [.reply, .categories, .phishing]))
    }
}
