import SwiftUI

/// What mail is translated into, when, and by whom.
struct TranslationSettings: View {
    @Environment(AppModel.self) private var app
    @State private var setup: TranslationSetup
    @State private var isClearing = false
    @FocusState private var focus: Field?

    private enum Field { case key, region, address, model }

    init(app: AppModel) { _setup = State(initialValue: TranslationSetup(app: app)) }

    var body: some View {
        SettingsFrame(Words.translation) {
            CellGroup {
                SettingsMenuRow(
                    Text("翻译成"), shown: Text(verbatim: Self.name(of: setup.target.isEmpty ? Launch.language : setup.target)),
                    choices: targets, selection: Binding { setup.target } set: { setup.translate(into: $0) }
                )
                SettingsSegmentRow(Text("什么时候翻译"), choices: [
                    SettingsChoice(false, Text("手动翻译")), SettingsChoice(true, Text("外语邮件总是翻译")),
                ], selection: Binding { setup.isAutomatic } set: { setup.translateAutomatically($0) })
            }
            CellGroup(Text("翻译引擎"), footer: Text("保留邮件原来的排版、链接和图片位置。密钥存在系统钥匙串里。")) {
                ForEach(TranslationEngine.all) { engine in
                    let isChosen = engine.id == setup.engine?.id
                    Button { setup.choose(engine) } label: {
                        Cell(Text(engine.name), detail: Text(engine.detail)) { CellValue(mark: isChosen ? .tick : .none) }
                    }
                    .buttonStyle(.cell)
                    .accessibilityAddTraits(isChosen ? .isSelected : [])
                }
            }
            if let engine = setup.engine, engine.takesKey { CellGroup(Text(engine.name)) { fields(of: engine) } }
            CellGroup {
                if setup.engine?.id == "ai", !setup.hasKey, !setup.isSwitching { SettingsActionRow(Text("先设置好 AI 服务"), action: app.openAISettings) { CellValue() } }
                ServiceCheckRows(Text("测试翻译"), setup: setup)
                SettingsActionRow(Text("清除本地译文缓存"), action: clear) { if isClearing { ProgressView() } }.disabled(isClearing)
            }
        }
        .animation(Motion.standard, value: setup.engine?.id)
        .animation(Motion.standard, value: setup.check)
        .animation(Motion.standard, value: setup.hasKey)
        .sensoryFeedback(.selection, trigger: setup.engine?.id) { before, _ in before != nil }
        .onChange(of: focus) { before, _ in if before != nil { setup.commit() } }
        .task { await setup.appear() }
        .onDisappear { setup.leave() }
    }

    @ViewBuilder private func fields(of engine: TranslationEngine) -> some View {
        ServiceKeyRows(setup: setup).focused($focus, equals: .key)
        switch engine.id {
        case "deepl":
            SettingsFieldRow(Text("接口地址"), text: $setup.deeplAddress, prompt: Text("可选，留空自动识别"), kind: .address)
                .focused($focus, equals: .address)
        case "microsoft":
            SettingsFieldRow(Text("区域"), text: $setup.region, prompt: Text("全局填 global")).focused($focus, equals: .region)
        default:
            SettingsFieldRow(Text("接口地址"), text: $setup.address, prompt: Text(verbatim: "https://"), kind: .address).focused($focus, equals: .address)
            SettingsFieldRow(Text("模型"), text: $setup.model, prompt: Text("模型名称")).focused($focus, equals: .model)
        }
    }

    private func clear() {
        isClearing = true
        app.attempt {
            defer { isClearing = false }
            let count = try await app.core.clearTranslations()
            app.toasts.show(count == 0 ? "没有译文缓存" : "已清除 \(count) 条译文", icon: "trash")
        }
    }

    // MARK: Languages

    private var targets: [SettingsChoice<String>] {
        [SettingsChoice("", Text("跟随界面语言"))] + Self.codes.map { SettingsChoice($0, Text(verbatim: Self.name(of: $0))) }
    }

    private static let codes = ["zh-CN", "zh-TW", "en", "ja", "ko", "fr", "de", "es", "pt", "it", "ru", "nl", "pl", "ar", "uk", "id", "ca"]

    /// A language in its own words.
    private static func name(of code: String) -> String {
        switch code {
        case "zh-CN": return "简体中文"
        case "zh-TW": return "繁體中文"
        default:
            let locale = Locale(identifier: code)
            return locale.localizedString(forLanguageCode: code)?.capitalized(with: locale) ?? code
        }
    }
}
