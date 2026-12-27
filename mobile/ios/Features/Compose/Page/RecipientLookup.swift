import SwiftUI

/// Finds people while an address is typed, and makes addresses of what was typed.
@Observable
final class RecipientLookup {
    struct Suggestion: Identifiable, Equatable {
        var person: Recipient
        /// Only the end of the address was found.
        var isCompletion = false
        var id: String { person.id }
    }

    typealias Field = ComposeModel.Field

    /// The field that is typed in, and what fits.
    private(set) var field: Field?
    private(set) var suggestions: [Suggestion] = []
    /// The people written to most.
    private(set) var favourites: [Recipient] = []

    @ObservationIgnored private unowned let model: ComposeModel
    @ObservationIgnored private var search: Task<Void, Never>?

    init(model: ComposeModel) { self.model = model }

    func loadFavourites() async {
        let own = Set(model.app.accounts.map { $0.email.lowercased() })
        let known = (try? await model.core.contacts(matching: "")) ?? []
        favourites = known.map { Recipient(email: $0.email, name: $0.name) }.filter { !own.contains($0.id) }.prefix(8).map(\.self)
    }

    // MARK: Typing

    func didType(_ text: String, in field: Field, isChoosing: Bool) {
        self.field = field
        if !isChoosing, let last = text.last, isEnd(last, of: text) { return commit(field) }
        search?.cancel()
        let query = HTMLText.trimmed(text)
        guard !query.isEmpty else { return clear() }
        search = Task { [model] in
            try? await Task.sleep(for: .milliseconds(80))
            guard !Task.isCancelled else { return }
            let found = await suggestions(for: isChoosing ? query.replacing(" ", with: "") : query, in: field, of: model)
            guard !Task.isCancelled else { return }
            withAnimation(Motion.quick) { suggestions = found }
        }
    }

    /// A comma ends an address. So does a space, except in a name that is still being typed.
    private func isEnd(_ character: Character, of text: String) -> Bool {
        if ",;，；、\n".contains(character) { return true }
        guard character.isWhitespace else { return false }
        let word = HTMLText.trimmed(text)
        return word.contains("@") || suggestions.contains { $0.person.name.lowercased() == word.lowercased() }
    }

    private func suggestions(for query: String, in field: Field, of model: ComposeModel) async -> [Suggestion] {
        let used = Set(model[field].map(\.id))
        let found = ((try? await model.core.contacts(matching: query)) ?? []).filter { !used.contains($0.email.lowercased()) }
        if !found.isEmpty { return found.prefix(5).map { Suggestion(person: Recipient(email: $0.email, name: $0.name)) } }
        guard let typed = AddressRules.typedDomain(query) else { return [] }
        let known = (model.everyone.map(\.email) + model.app.accounts.map(\.email)).compactMap(AddressRules.domain)
        let others = (try? await model.core.contacts(matching: "@\(typed.domain)")) ?? []
        let domains = known + others.compactMap { AddressRules.domain(of: $0.email) } + Self.commonDomains
        return AddressRules.completions(of: query, domains: domains, limit: 4).map { Suggestion(person: Recipient(email: $0), isCompletion: true) }
    }

    private static let commonDomains = ["gmail.com", "outlook.com", "qq.com", "163.com", "icloud.com", "126.com", "foxmail.com", "hotmail.com"]

    // MARK: Taking over

    func pick(_ suggestion: Suggestion) {
        guard let field else { return }
        Haptic.tick()
        model.setTyped("", in: field)
        withAnimation(Motion.quick) { model.add([suggestion.person], to: field) }
        clear()
    }

    /// Return takes the first suggestion, or what was typed. In an empty field it goes on.
    func didReturn(in field: Field) {
        if HTMLText.trimmed(model.typed(in: field)).isEmpty { return model.setFocus(.subject) }
        if let first = suggestions.first { pick(first) } else { commit(field) }
    }

    func paste(_ text: String, in field: Field) -> Bool {
        let people = AddressRules.parse(text)
        guard people.contains(where: \.isSendable) else { return false }
        take(people, in: field)
        return true
    }

    func didLeave(_ field: Field) {
        commit(field)
        if self.field == field { self.field = nil }
    }

    func commit(_ field: Field) {
        let people = AddressRules.parse(model.typed(in: field))
        model.setTyped("", in: field)
        if !people.isEmpty { take(people, in: field) }
        clear()
    }

    /// Adds people under the names they are known by.
    private func take(_ people: [Recipient], in field: Field) {
        let named = people.map { person in
            suggestions.first { !$0.isCompletion && ($0.person.id == person.id || $0.person.name.lowercased() == person.id) }?.person ?? person
        }
        withAnimation(Motion.quick) { model.add(named, to: field) }
        for person in named where person.name.isEmpty {
            Task { [model] in
                let found = (try? await model.core.contacts(matching: person.email)) ?? []
                let known = found.first { $0.email.lowercased() == person.id || $0.name.lowercased() == person.id }
                if let known, !known.name.isEmpty { model.replace(person, with: Recipient(email: known.email, name: known.name)) }
            }
        }
    }

    private func clear() {
        search?.cancel()
        if !suggestions.isEmpty { withAnimation(Motion.quick) { suggestions = [] } }
    }
}
