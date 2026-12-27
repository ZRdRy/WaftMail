import Foundation

nonisolated extension [String] {
    /// These sentences as one text, with a space between them where the language sets one.
    /// Chinese and Japanese do not.
    func asOneText(in language: String = Bundle.main.preferredLocalizations.first ?? "zh-Hans") -> String {
        let gap = ["zh", "ja"].contains { language.hasPrefix($0) } ? "" : " "
        return map { $0.trimmingCharacters(in: .whitespaces) }.joined(separator: gap)
    }
}
