import SwiftUI

/// The AI service that writes and checks mail, and the small model that sorts it.
struct AISettings: View {
    @Environment(AppModel.self) private var app
    @State private var setup: AISetup
    @State private var sorting: SortingSetup
    @FocusState private var focus: Field?

    private enum Field { case key, model, address }

    init(app: AppModel) {
        _setup = State(initialValue: AISetup(app: app))
        _sorting = State(initialValue: SortingSetup(app: app))
    }

    var body: some View {
        SettingsFrame("AI 与安全") {
            CellGroup(footer: Text("用于起草回复、润色、提取待办和复核可疑邮件。")) {
                ToggleCell(Text("启用 AI 助手"), isOn: Binding { setup.isOn } set: { setup.turn($0) })
            }
            if setup.isOn {
                CellGroup(Text("AI 模型"), footer: keyAdvice) {
                    SettingsMenuRow(
                        Text("服务商"), choices: AIService.all.map { SettingsChoice($0.id, Text($0.name)) },
                        selection: Binding { setup.service.id } set: { setup.choose($0) }
                    )
                    SettingsFieldRow(Text("模型"), text: $setup.model, prompt: Text("模型名称")).focused($focus, equals: .model)
                    ServiceKeyRows(setup: setup, source: setup.service.keys).focused($focus, equals: .key)
                    SettingsFieldRow(Text("地址"), text: $setup.address, prompt: Text(verbatim: "https://"), kind: .address).focused($focus, equals: .address)
                    ServiceCheckRows(Text("测试连接"), setup: setup)
                }
                CellGroup(Text("AI 功能")) {
                    let replies = app.settings.aiReply ?? .standard
                    SettingsPageRow(Text("AI 回复"), value: Text("\(replies.quickReplies.count) 个快捷回复"), page: .aiReply)
                    SettingsPageRow(Text("待办提取"), value: app.settings.autoExtractTodos ? Text("自动") : Text("手动"), page: .todos)
                    // The same switch as on the page about reading. Turning it on is the consent
                    // to send the mail, so it says what goes out.
                    ToggleCell(
                        Text("AI 复核可疑邮件"), detail: Text("打开邮件时把域名和脱敏摘录发给 AI 服务"),
                        isOn: Binding { setup.reviewsMail } set: { setup.reviewMail($0) }
                    )
                }
            }
            SortingGroup(setup: sorting)
        }
        .animation(Motion.standard, value: setup.isOn)
        .animation(Motion.standard, value: setup.service.id)
        .animation(Motion.standard, value: setup.check)
        .animation(Motion.standard, value: setup.hasKey)
        .onChange(of: focus) { before, _ in if before != nil { setup.commit() } }
        .task {
            await setup.appear()
            await sorting.appear()
        }
        .onDisappear {
            setup.leave()
            sorting.leave()
        }
    }

    private var keyAdvice: Text {
        app.iCloud.isOn
            ? Text("密钥存在钥匙串里，也会加密后同步到你的其他设备。修改后自动测试并保存。")
            : Text("密钥只存在这台手机的钥匙串里。修改后自动测试并保存。")
    }
}
