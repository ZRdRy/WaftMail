import SwiftUI

/// A service with a model that reads and writes mail, and what to fill in for it.
struct AIService: Identifiable {
    var id: String
    var name: LocalizedStringResource
    var address = ""
    var model = ""
    /// Who hands out its keys, and where.
    var keys: (name: String, page: String)?

    static let all = [
        AIService(
            id: "deepseek", name: "DeepSeek", address: "https://api.deepseek.com/v1", model: "deepseek-flash",
            keys: ("DeepSeek", "https://platform.deepseek.com/api_keys")
        ),
        AIService(
            id: "openai", name: "OpenAI", address: "https://api.openai.com/v1", model: "gpt-6-luna",
            keys: ("OpenAI", "https://platform.openai.com/api-keys")
        ),
        AIService(
            id: "anthropic", name: "Claude", address: "https://api.anthropic.com/v1", model: "claude-haiku-5-5",
            keys: ("Claude", "https://platform.claude.com/settings/keys")
        ),
        AIService(
            id: "gemini", name: "Gemini", address: "https://generativelanguage.googleapis.com/v1beta/openai", model: "gemini-3.8-flash",
            keys: ("Google AI Studio", "https://aistudio.google.com/apikey")
        ),
        AIService(
            id: "openrouter", name: "OpenRouter", address: "https://openrouter.ai/api/v1", model: "openai/gpt-6-luna",
            keys: ("OpenRouter", "https://openrouter.ai/keys")
        ),
        AIService(
            id: "siliconflow", name: "硅基流动", address: "https://api.siliconflow.cn/v1", model: "deepseek-ai/DeepSeek-V4-Flash",
            keys: (String(localized: "硅基流动"), "https://cloud.siliconflow.cn/account/ak")
        ),
        AIService(id: "custom", name: "自定义"),
    ]

    /// Any service this app does not list is one of the user's own.
    static func with(_ id: String) -> AIService { all.first { $0.id == id } ?? all[all.count - 1] }
}

/// The AI service, and what else is chosen beside it.
@Observable final class AISetup: ServiceSetup {
    private(set) var isOn = false
    private(set) var reviewsMail = false
    private(set) var service = AIService.all[0]
    var model = ""
    var address = ""
    private var saved: AiConfig?
    @ObservationIgnored private var profiles: [String: AiProviderConfig] = [:]

    override func read() async throws -> () -> Void {
        let config = try await app.core.aiConfig()
        return { [self] in
            saved = config
            service = .with(config.providerPreset)
            address = config.baseUrl
            model = config.model
            profiles = config.providerConfigs ?? [:]
            profiles[service.id] = AiProviderConfig(
                baseUrl: address, model: model, extraBody: config.extraBody, thinkingEnabled: config.thinkingEnabled
            )
            revert()
        }
    }

    override var hasKey: Bool { saved.map { $0.hasApiKey && $0.providerPreset == service.id } ?? false }

    override var missing: LocalizedStringResource? {
        if address.isEmpty { return "还差地址" }
        return model.isEmpty ? "还差模型" : nil
    }

    override var isChanged: Bool { saved.map { (service.id, address, model) != ($0.providerPreset, $0.baseUrl, $0.model) } ?? false }

    override var canSave: Bool { !address.isEmpty }

    override func tidy() {
        address = address.trimmingCharacters(in: .whitespacesAndNewlines)
        model = model.trimmingCharacters(in: .whitespacesAndNewlines)
        if address.isEmpty { address = service.address }
        if model.isEmpty { model = service.model }
    }

    private func request(key: String?) -> SaveAiConfigRequest {
        SaveAiConfigRequest(
            enabled: isOn, providerPreset: service.id, baseUrl: address, model: model, autoAnalyzePhishing: reviewsMail, apiKey: key,
            extraBody: profiles[service.id]?.extraBody,
            thinkingEnabled: profiles[service.id]?.thinkingEnabled ?? false
        )
    }

    override func save(key: String?) -> () async throws -> Void {
        var request = request(key: key)
        // Until the address of the new service is filled in, the one kept so far stays.
        if !canSave, let saved {
            (request.providerPreset, request.baseUrl, request.model) = (saved.providerPreset, saved.baseUrl, saved.model)
            request.extraBody = saved.extraBody
            request.thinkingEnabled = saved.thinkingEnabled
        }
        return { [app] in self.saved = try await app.core.saveAIConfig(request) }
    }

    override func ask(key: String?) async throws -> ServiceAnswer {
        var request = request(key: key)
        request.enabled = true
        let result = try await app.core.testAI(request)
        return ServiceAnswer(ok: result.ok, message: CoreText.localized(result.message), detail: result.detail, milliseconds: result.latencyMs)
    }

    override func acceptKey() { isOn = true }

    override func revert() {
        guard let saved else { return }
        isOn = saved.enabled
        reviewsMail = saved.autoAnalyzePhishing
    }

    func turn(_ on: Bool) {
        isOn = on
        store()
    }

    func reviewMail(_ on: Bool) {
        reviewsMail = on
        store()
    }

    func choose(_ id: String) {
        guard id != service.id else { return }
        let current = profiles[service.id]
        profiles[service.id] = AiProviderConfig(
            baseUrl: address, model: model, extraBody: current?.extraBody, thinkingEnabled: current?.thinkingEnabled
        )
        forgetTries()
        service = .with(id)
        let profile = profiles[service.id]
        address = profile?.baseUrl ?? service.address
        model = profile?.model ?? service.model
        if canSave { storeSwitch() }
    }
}
