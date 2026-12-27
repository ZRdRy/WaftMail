import Foundation
import Testing
@testable import Waft

/// How the pages of the AI, translation and sorting services keep what is typed, and try it.
@MainActor struct SettingsServicesTests {
    /// A service that answers as it is told and writes down what it is asked.
    private final class Stub: ServiceSetup {
        var field = "old"
        var accepts = true
        var refusesToSave = false
        var askTakes = Duration.zero
        /// How long each save takes, in turn.
        var savesTake: [Duration] = []
        private(set) var log: [String] = []
        private(set) var kept = (field: "old", key: String?.none)

        init(key: String? = nil) {
            super.init(app: .shared)
            kept.key = key
        }

        override var hasKey: Bool { kept.key != nil }
        override var isChanged: Bool { field != kept.field }
        override var missing: LocalizedStringResource? { field.isEmpty ? "还差地址" : nil }
        override var canSave: Bool { !field.isEmpty }

        override func save(key: String?) -> () async throws -> Void {
            let field = field
            let takes = savesTake.isEmpty ? .zero : savesTake.removeFirst()
            return {
                try await Task.sleep(for: takes)
                if self.refusesToSave { throw CoreError(message: "没有存下") }
                self.kept.field = field
                if let key { self.kept.key = key.isEmpty ? nil : key }
                self.log.append("save \(field) \(key ?? "–")")
            }
        }

        override func ask(key: String?) async throws -> ServiceAnswer {
            log.append("ask \(key ?? "–")")
            try await Task.sleep(for: askTakes)
            return ServiceAnswer(ok: accepts, message: accepts ? "" : "密钥不对", milliseconds: 12)
        }
    }

    private func until(_ happened: () -> Bool, _ location: SourceLocation = #_sourceLocation) async throws {
        for _ in 0..<200 where !happened() { try await Task.sleep(for: .milliseconds(10)) }
        #expect(happened(), sourceLocation: location)
    }

    @Test func aNewKeyIsKeptOnceTheServiceAcceptsIt() async throws {
        let setup = Stub()
        await setup.appear()
        setup.key = " new \n"
        setup.commit()
        #expect(setup.check == .trying)
        try await until { setup.check == .works(milliseconds: 12, sample: nil) }
        #expect(setup.log == ["ask new", "save old new"])
        #expect(setup.key.isEmpty)
        #expect(setup.hasKey)
    }

    @Test func aRefusedKeyIsNotKeptUnlessTheUserWantsIt() async throws {
        let setup = Stub()
        setup.accepts = false
        await setup.appear()
        setup.key = "new"
        setup.commit()
        try await until { setup.check == .fails(message: "密钥不对", detail: "") }
        #expect(!setup.hasKey)
        setup.commit()
        #expect(setup.log == ["ask new"], "the same key is not tried again by itself")
        setup.keepAnyway()
        try await until { setup.hasKey && setup.check == nil }
        #expect(setup.key.isEmpty)
    }

    @Test func aChangedFieldIsKeptThenTriedWithTheKeyThereIs() async throws {
        let setup = Stub(key: "kept")
        await setup.appear()
        setup.commit()
        #expect(setup.check == nil, "nothing changed")
        setup.field = "new"
        setup.commit()
        try await until { setup.check == .works(milliseconds: 12, sample: nil) }
        #expect(setup.log == ["save new –", "ask –"])
    }

    @Test func anUnfinishedPageIsNeitherKeptNorTried() async throws {
        let setup = Stub(key: "kept")
        await setup.appear()
        setup.field = ""
        setup.commit()
        try await Task.sleep(for: .milliseconds(50))
        #expect(setup.log.isEmpty)
        #expect(setup.gap != nil)
    }

    @Test func aSlowSaveIsNotOvertaken() async throws {
        let setup = Stub(key: "kept")
        setup.savesTake = [.milliseconds(80), .zero]
        await setup.appear()
        setup.field = "first"
        setup.store()
        setup.field = "second"
        #expect(await setup.store().value)
        #expect(setup.log == ["save first –", "save second –"])
        #expect(setup.kept.field == "second")
    }

    @Test func theAnswerForAnotherServiceIsDropped() async throws {
        let setup = Stub()
        setup.askTakes = .milliseconds(60)
        await setup.appear()
        setup.key = "new"
        setup.commit()
        try await until { setup.log == ["ask new"] }
        setup.forgetTries()
        try await Task.sleep(for: .milliseconds(120))
        #expect(setup.check == nil)
        #expect(!setup.hasKey)
    }

    @Test func aRefusedSaveIsShown() async throws {
        let setup = Stub(key: "kept")
        setup.refusesToSave = true
        await setup.appear()
        setup.field = "new"
        setup.commit()
        try await until { setup.check == .fails(message: CoreError(message: "没有存下").localizedDescription, detail: "") }
        #expect(setup.kept.field == "old")
        #expect(!setup.log.contains { $0.hasPrefix("ask") })
    }
}
