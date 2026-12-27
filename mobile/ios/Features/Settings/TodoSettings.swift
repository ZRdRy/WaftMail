import SwiftUI

/// Whether the AI looks for to-dos in new mail, how far back, and what counts as one.
struct TodoSettings: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        SettingsFrame("待办提取") {
            CellGroup(footer: Text("开启后，符合范围的未读来信会发给你配置的 AI 服务，用来找出要做的事。")) {
                ToggleCell(Text("自动提取待办"), isOn: app.binding(\.autoExtractTodos))
                if app.settings.autoExtractTodos {
                    SettingsSegmentRow(Text("提取范围"), choices: [
                        SettingsChoice(24, Text("24 小时")), SettingsChoice(48, Text("48 小时")), SettingsChoice(168, Text("7 天")),
                    ], selection: app.binding(\.todoScanHours))
                    if !app.aiEnabled { SettingsActionRow(Text("先设置好 AI 服务"), action: app.openAISettings) { CellValue() } }
                }
            }
            CellGroup(Text("提取规则")) {
                SettingsLongText(
                    Text("提取规则"), saved: app.binding(\.todoRules),
                    prompt: Text("例如：只提取需要我本人去做的事；忽略营销和系统通知；有截止时间的写明日期"), limit: 1000
                )
                examples
            } accessory: {
                if !app.settings.todoRules.isEmpty {
                    Button("恢复默认", action: restore).font(13, .semibold).foregroundStyle(.brandText)
                }
            }
        }
        .animation(Motion.standard, value: app.settings.autoExtractTodos)
        .animation(Motion.standard, value: app.settings.todoRules.isEmpty)
    }

    // MARK: Rules most people want

    private static let rules: [LocalizedStringResource] = ["只提取需要我本人去做的事", "忽略营销、订阅和系统通知", "会议邀请也算一项待办", "待办标题不超过 15 个字"]

    private var lines: [String] {
        app.settings.todoRules.split(whereSeparator: \.isNewline).map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
    }

    private var examples: some View {
        Flow(spacing: 8) {
            ForEach(Self.rules.map { String(localized: $0) }, id: \.self) { rule in
                let isOn = lines.contains(rule)
                Button { toggle(rule) } label: {
                    HStack(spacing: 6) {
                        Image(systemName: isOn ? "checkmark" : "plus")
                            .font(.system(size: 12, weight: .semibold))
                            .foregroundStyle(isOn ? .brand : .ink3)
                            .contentTransition(.symbolEffect(.replace))
                        Text(verbatim: rule).font(14)
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .background(.wash, in: .capsule)
                    .contentShape(.rect.inset(by: -4))
                }
                .buttonStyle(.pressable)
                .accessibilityAddTraits(isOn ? .isSelected : [])
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 14)
        .sensoryFeedback(.selection, trigger: lines)
    }

    /// Each rule is a line of its own, so that it can be taken out again.
    private func toggle(_ rule: String) {
        var lines = lines
        if lines.contains(rule) { lines.removeAll { $0 == rule } } else { lines.append(rule) }
        app.updateSettings { $0.todoRules = lines.joined(separator: "\n") }
    }

    private func restore() {
        let before = app.settings.todoRules
        app.updateSettings { $0.todoRules = "" }
        app.toasts.show("已恢复默认的提取规则", icon: "arrow.counterclockwise") { app.updateSettings { $0.todoRules = before } }
    }
}
