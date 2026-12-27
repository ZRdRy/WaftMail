import Foundation
import Testing
@testable import Waft

/// The real services against the mail code: which key is kept for what.
@MainActor @Suite(.serialized) struct SettingsKeysTests {
    let app = AppModel.shared

    init() async throws {
        try await until(20) { if case .ready = AppModel.shared.phase { true } else { false } }
    }

    private func until(_ seconds: Double = 5, _ location: SourceLocation = #_sourceLocation, _ happened: () -> Bool) async throws {
        let end = Date.now.addingTimeInterval(seconds)
        while !happened(), Date.now < end { try await Task.sleep(for: .milliseconds(20)) }
        #expect(happened(), sourceLocation: location)
    }

    private func paste(_ key: String, into setup: ServiceSetup) async throws {
        setup.key = key
        setup.commit()
        try await until { setup.key.isEmpty && setup.hasKey }
    }

    @Test func eachServiceKeepsItsOwnKey() async throws {
        let setup = AISetup(app: app)
        await setup.appear()
        setup.choose("openai")
        #expect(setup.address == "https://api.openai.com/v1")
        try await until { !setup.isSwitching }
        #expect(!setup.hasKey)
        try await paste("sample-openai", into: setup)

        setup.choose("gemini")
        try await until { !setup.isSwitching }
        #expect(!setup.hasKey)
        setup.choose("openai")
        try await until { !setup.isSwitching }
        #expect(setup.hasKey)

        let kept = try await app.core.aiConfig()
        #expect((kept.providerPreset, kept.model, kept.hasApiKey) == ("openai", setup.model, true))
    }

    @Test func aKeyIsNotSentToAnotherAddress() async throws {
        let setup = AISetup(app: app)
        await setup.appear()
        setup.choose("siliconflow")
        try await until { !setup.isSwitching }
        try await paste("sample-silicon", into: setup)

        setup.address = "https://proxy.example/v1"
        setup.commit()
        try await until { !setup.hasKey }
        #expect(try await app.core.aiConfig().baseUrl == "https://proxy.example/v1")
        #expect(setup.check != .trying, "there is no key to try it with")

        // Left empty, the address is that of the service again, and so is the key.
        setup.address = ""
        setup.commit()
        try await until { setup.hasKey }
        #expect(setup.address == "https://api.siliconflow.cn/v1")
    }

    @Test func aServiceOfOnesOwnIsKeptOnceItHasAnAddress() async throws {
        let setup = AISetup(app: app)
        await setup.appear()
        setup.choose("deepseek")
        try await until { !setup.isSwitching }

        setup.choose("custom")
        #expect(setup.gap != nil)
        setup.reviewMail(true)
        #expect(await setup.store().value)
        #expect(try await app.core.aiConfig().providerPreset == "deepseek", "a switch does not drop the service in use")

        setup.address = " https://llm.example/v1 "
        setup.model = "small"
        setup.commit()
        #expect(await setup.store().value)
        let kept = try await app.core.aiConfig()
        #expect((kept.providerPreset, kept.baseUrl, kept.model) == ("custom", "https://llm.example/v1", "small"))
    }

    @Test func aWorkspaceIsShownByItsHost() async throws {
        let setup = SortingSetup(app: app)
        await setup.appear()
        setup.choose("aliyun")
        #expect(setup.fields.model == "decision-model")
        #expect(setup.gap != nil)
        setup.fields.address = "llm-sample123"
        setup.commit()
        #expect(await setup.store().value)

        let again = SortingSetup(app: app)
        await again.appear()
        #expect(again.service.id == "aliyun")
        #expect(again.fields.address == "llm-sample123.cn-beijing.maas.aliyuncs.com")
        #expect(!again.isChanged, "opening the page changes nothing")
        #expect(!again.hasKey)
    }

    @Test func freeEnginesNeedNoKey() async throws {
        let setup = TranslationSetup(app: app)
        await setup.appear()
        setup.choose(.with("google"))
        try await until { !setup.isSwitching }
        #expect(setup.gap == nil)

        setup.choose(.with("deepl"))
        try await until { !setup.isSwitching }
        #expect(setup.gap != nil)
        try await paste("sample-deepl", into: setup)
        #expect(setup.gap == nil)

        setup.askToRemoveKey()
        app.toasts.question?.run()
        app.toasts.question = nil
        try await until { !setup.hasKey }
        #expect(setup.gap != nil)
    }
}
