import SwiftUI

/// What the AI can do to a text that is there: first the text as a whole, then length, tone and
/// language in pairs. The values are the names the mail code uses.
nonisolated enum Polish: String, CaseIterable, Identifiable {
    case polish, grammar, organize
    case shorter, formal, english = "translate_en"
    case longer, friendly, chinese = "translate_zh"

    var id: String { rawValue }

    var name: LocalizedStringResource {
        switch self {
        case .polish: "润色优化"
        case .grammar: "纠错排版"
        case .organize: "整理结构"
        case .shorter: "更简洁"
        case .formal: "更专业"
        case .english: "译英文"
        case .longer: "更详尽"
        case .friendly: "更友好"
        case .chinese: "译中文"
        }
    }

    enum Sign { case icon(String), letters(String) }

    var sign: Sign {
        switch self {
        case .polish: .icon("wand.and.stars")
        case .grammar: .icon("text.badge.checkmark")
        case .organize: .icon("list.bullet.rectangle")
        case .shorter: .icon("arrow.down.and.line.horizontal.and.arrow.up")
        case .formal: .icon("briefcase")
        case .english: .letters("En")
        case .longer: .icon("arrow.up.and.line.horizontal.and.arrow.down")
        case .friendly: .icon("face.smiling")
        case .chinese: .letters("中")
        }
    }
}
