import SwiftUI

/// A service with a small, quick model that sorts the inbox.
struct SortingService: Identifiable {
    var id: String
    var name: LocalizedStringResource
    var model = ""
    /// How it is spoken to: "systemone", made for decisions, or "chat".
    var interface = "chat"
    /// Who hands out its keys, and where.
    var keys: (name: String, page: String)?

    static let all = [
        SortingService(id: "jev", name: "Jev", model: "jev-latest", interface: "systemone", keys: ("TypeSafe", "https://console.typesafe.ai/")),
        SortingService(
            id: "aliyun", name: "阿里云百炼", model: "decision-model", interface: "systemone",
            keys: (String(localized: "阿里云百炼"), "https://bailian.console.aliyun.com/cn-beijing/model/settings/api-key")
        ),
        SortingService(
            id: "tencent", name: "腾讯云", model: "hy4-flash",
            keys: (String(localized: "腾讯云"), "https://console.cloud.tencent.com/tokenhub/apikey")
        ),
        SortingService(id: "custom", name: "自定义"),
    ]

    static func with(_ id: String) -> SortingService { all.first { $0.id == id } ?? all[0] }

    /// The addresses of the others are known.
    var takesAddress: Bool { id == "aliyun" || id == "custom" }
}

/// The model that sorts the inbox, and which of its judgements are wanted.
@Observable final class SortingSetup: ServiceSetup {
    enum Feature: CaseIterable { case reply, categories, sendCheck, phishing }

    /// What is filled in for a service.
    struct Fields: Equatable {
        /// What the user typed, not the full address made of it.
        var address = ""
        var model: String
        var interface: String

        init(_ service: SortingService) {
            model = service.model
            interface = service.interface
        }

        init(_ config: DecisionConfig) {
            let service = SortingService.with(config.provider)
            self.init(service)
            if !config.model.isEmpty { model = config.model }
            if service.id == "custom" { (address, interface) = (config.baseUrl, config.protocol) }
            if service.id == "aliyun", let host = URL(string: config.baseUrl)?.host()?.lowercased(), host.hasSuffix(".maas.aliyuncs.com") {
                address = host
            }
        }
    }

    private(set) var isOn = false
    private(set) var features = Set(Feature.allCases)
    private(set) var service = SortingService.all[0]
    var fields = Fields(SortingService.all[0])
    private var saved: DecisionConfig?
    /// What was typed for the services looked at during this visit.
    @ObservationIgnored private var typed: [String: Fields] = [:]

    override func read() async throws -> () -> Void {
        let config = try await app.core.decisionConfig()
        return { [self] in
            saved = config
            service = .with(config.provider)
            fields = Fields(config)
            revert()
        }
    }

    override var hasKey: Bool { saved.map { $0.hasApiKey && $0.provider == service.id } ?? false }

    override var missing: LocalizedStringResource? {
        if service.takesAddress, fields.address.isEmpty { return "还差地址" }
        return fields.model.isEmpty ? "还差模型" : nil
    }

    override var isChanged: Bool { saved.map { service.id != $0.provider || fields != Fields($0) } ?? false }

    override var canSave: Bool { !service.takesAddress || !fields.address.isEmpty }

    override func tidy() {
        fields.address = fields.address.trimmingCharacters(in: .whitespacesAndNewlines)
        fields.model = fields.model.trimmingCharacters(in: .whitespacesAndNewlines)
        if fields.model.isEmpty { fields.model = service.model }
    }

    private func request(_ service: SortingService, _ fields: Fields, key: String?) -> SaveDecisionConfigRequest {
        SaveDecisionConfigRequest(
            enabled: isOn, provider: service.id, baseUrl: fields.address, model: fields.model, protocol: fields.interface,
            reply: features.contains(.reply), categories: features.contains(.categories),
            sendCheck: features.contains(.sendCheck), phishing: features.contains(.phishing), apiKey: key
        )
    }

    override func save(key: String?) -> () async throws -> Void {
        // Until the address of the new service is filled in, the one kept so far stays.
        let stays = canSave ? nil : saved
        let request = stays.map { request(.with($0.provider), Fields($0), key: key) } ?? request(service, fields, key: key)
        return { [app] in self.saved = try await app.core.saveDecisionConfig(request) }
    }

    override func ask(key: String?) async throws -> ServiceAnswer {
        var request = request(service, fields, key: key)
        request.enabled = true
        let result = try await app.core.testDecision(request)
        return ServiceAnswer(ok: result.ok, message: CoreText.localized(result.message), detail: result.detail, milliseconds: result.latencyMs)
    }

    override func revert() {
        guard let saved else { return }
        isOn = saved.enabled
        features = []
        if saved.reply { features.insert(.reply) }
        if saved.categories { features.insert(.categories) }
        if saved.sendCheck { features.insert(.sendCheck) }
        if saved.phishing { features.insert(.phishing) }
    }

    func turn(_ on: Bool) {
        isOn = on
        store()
    }

    func want(_ feature: Feature, _ on: Bool) {
        if on { features.insert(feature) } else { features.remove(feature) }
        store()
    }

    func choose(_ id: String) {
        guard id != service.id else { return }
        typed[service.id] = fields
        forgetTries()
        service = .with(id)
        fields = typed[id] ?? (saved?.provider == id ? saved.map { Fields($0) } : nil) ?? Fields(service)
        if canSave { storeSwitch() }
    }

    func speak(_ interface: String) {
        guard interface != fields.interface else { return }
        fields.interface = interface
        commit()
    }
}
