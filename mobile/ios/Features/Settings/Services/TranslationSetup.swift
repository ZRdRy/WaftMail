import SwiftUI

/// Who translates the mail.
struct TranslationEngine: Identifiable {
    var id: String
    var name: LocalizedStringResource
    var detail: LocalizedStringResource

    static let all = [
        TranslationEngine(id: "bing", name: "微软翻译", detail: "免配置 · 免费"),
        TranslationEngine(id: "google", name: "Google 翻译", detail: "免配置 · 免费"),
        TranslationEngine(id: "ai", name: "当前的 AI 模型", detail: "术语更自然"),
        TranslationEngine(id: "deepl", name: "DeepL", detail: "需要密钥"),
        TranslationEngine(id: "microsoft", name: "Azure Translator", detail: "需要密钥"),
        TranslationEngine(id: "custom_llm", name: "自定义模型", detail: "兼容 OpenAI 的接口"),
    ]

    static func with(_ id: String) -> TranslationEngine { all.first { $0.id == id } ?? all[1] }

    var takesKey: Bool { ["deepl", "microsoft", "custom_llm"].contains(id) }
}

/// What mail is translated into, when, and by whom.
@Observable final class TranslationSetup: ServiceSetup {
    private(set) var engine: TranslationEngine?
    /// A language code; empty follows the interface.
    private(set) var target = ""
    private(set) var isAutomatic = false
    /// DeepL's own address is known, but some reach it through another.
    var deeplAddress = ""
    var region = ""
    var address = ""
    var model = ""
    private var saved: TranslationConfig?

    override func read() async throws -> () -> Void {
        let config = try await app.core.translationConfig()
        return { [self] in
            saved = config
            deeplAddress = config.deeplEndpoint
            region = Self.region(of: config)
            address = config.customBaseUrl
            model = config.customModel
            revert()
        }
    }

    /// The AI may have been set up meanwhile.
    override func refresh() async {
        if engine?.id == "ai", let config = try? await app.core.translationConfig() { saved = config }
    }

    private static func region(of config: TranslationConfig) -> String {
        config.microsoftRegion.isEmpty ? "global" : config.microsoftRegion
    }

    /// Engines without a key count as having one; for the AI model it says whether the AI is ready.
    override var hasKey: Bool { saved.map { $0.hasApiKey && $0.provider == engine?.id } ?? false }

    override var needsKey: Bool { engine?.takesKey ?? false }

    override var missing: LocalizedStringResource? {
        switch engine?.id {
        case "ai": hasKey || isSwitching ? nil : "还没有设置 AI"
        case "custom_llm": address.isEmpty ? "还差地址" : model.isEmpty ? "还差模型" : nil
        default: nil
        }
    }

    override var isChanged: Bool {
        guard let saved else { return false }
        return (deeplAddress, region, address, model) != (saved.deeplEndpoint, Self.region(of: saved), saved.customBaseUrl, saved.customModel)
    }

    override func tidy() {
        deeplAddress = deeplAddress.trimmingCharacters(in: .whitespacesAndNewlines)
        region = region.trimmingCharacters(in: .whitespacesAndNewlines)
        address = address.trimmingCharacters(in: .whitespacesAndNewlines)
        model = model.trimmingCharacters(in: .whitespacesAndNewlines)
        if region.isEmpty { region = "global" }
    }

    private func request(key: String?) -> SaveTranslationConfigRequest {
        SaveTranslationConfigRequest(
            provider: engine?.id ?? "google", targetLanguage: target, autoTranslate: isAutomatic ? "always" : "manual",
            deeplEndpoint: deeplAddress, microsoftRegion: region, customBaseUrl: address, customModel: model, apiKey: key
        )
    }

    override func save(key: String?) -> () async throws -> Void {
        let request = request(key: key)
        return { [app] in self.saved = try await app.core.saveTranslationConfig(request) }
    }

    override func ask(key: String?) async throws -> ServiceAnswer {
        let result = try await app.core.testTranslation(request(key: key))
        return ServiceAnswer(
            ok: result.ok, message: CoreText.localized(result.message), milliseconds: result.latencyMs, sample: result.translatedSample
        )
    }

    override func revert() {
        guard let saved else { return }
        engine = .with(saved.provider)
        target = saved.targetLanguage
        isAutomatic = saved.autoTranslate == "always"
    }

    func choose(_ engine: TranslationEngine) {
        guard engine.id != self.engine?.id else { return }
        tidy()
        forgetTries()
        self.engine = engine
        storeSwitch()
    }

    func translate(into target: String) {
        self.target = target
        store()
    }

    func translateAutomatically(_ on: Bool) {
        isAutomatic = on
        store()
    }
}
