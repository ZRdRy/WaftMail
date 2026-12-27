import Foundation

/// Times as the lists and the reader write them, in the interface language.
enum DateText {
    /// In a list: the time today, "yesterday", the weekday this week, else the date.
    static func short(_ date: Date, now: Date = .now) -> String {
        switch days(from: date, to: now) {
        case 0: time(date)
        case 1: String(localized: "昨天")
        case 2..<7: date.formatted(.dateTime.weekday(.abbreviated))
        default: day(date, now: now)
        }
    }

    /// Above a message: the day and the time.
    static func full(_ date: Date, now: Date = .now) -> String {
        let day = switch days(from: date, to: now) {
        case 0: String(localized: "今天")
        case 1: String(localized: "昨天")
        default: "\(day(date, now: now)) \(date.formatted(.dateTime.weekday(.abbreviated)))"
        }
        return "\(day) \(time(date))"
    }

    /// Of something yet to come: "tonight 20:00", "tomorrow 09:00".
    static func future(_ date: Date, now: Date = .now) -> String {
        let day = switch days(from: now, to: date) {
        case ..<1: Calendar.current.component(.hour, from: date) >= 18 ? String(localized: "今晚") : String(localized: "今天")
        case 1: String(localized: "明天")
        case 2..<7: date.formatted(.dateTime.weekday(.abbreviated))
        default: day(date, now: now)
        }
        return "\(day) \(time(date))"
    }

    /// The heading a conversation stands under in a list.
    static func group(_ date: Date, now: Date = .now) -> String {
        switch days(from: date, to: now) {
        case ..<1: String(localized: "今天")
        case 1: String(localized: "昨天")
        case 2..<7: String(localized: "近 7 天")
        default: String(localized: "更早")
        }
    }

    static func time(_ date: Date) -> String { date.formatted(.dateTime.hour().minute()) }

    /// The date, with the year when it is not this one.
    static func day(_ date: Date, now: Date = .now) -> String {
        Calendar.current.isDate(date, equalTo: now, toGranularity: .year)
            ? date.formatted(.dateTime.month().day())
            : date.formatted(.dateTime.year().month().day())
    }

    /// Whole calendar days between two moments.
    static func days(from start: Date, to end: Date) -> Int {
        let calendar = Calendar.current
        return calendar.dateComponents([.day], from: calendar.startOfDay(for: start), to: calendar.startOfDay(for: end)).day ?? 0
    }
}
