import Foundation
import Testing
@testable import Waft

struct DateTextTests {
    private let now = Calendar.current.date(from: DateComponents(year: 2026, month: 12, day: 23, hour: 9, minute: 41))!

    private func date(_ day: Int, _ hour: Int, month: Int = 12, year: Int = 2026) -> Date {
        Calendar.current.date(from: DateComponents(year: year, month: month, day: day, hour: hour))!
    }

    @Test func daysAreCalendarDays() {
        #expect(DateText.days(from: date(22, 23), to: date(23, 0)) == 1)
        #expect(DateText.days(from: date(23, 0), to: date(23, 23)) == 0)
    }

    @Test func aListSaysTheTimeOnlyToday() {
        #expect(DateText.short(date(23, 1), now: now) == DateText.time(date(23, 1)))
        #expect(DateText.short(date(22, 23), now: now) == String(localized: "昨天"))
        #expect(DateText.short(date(1, 8), now: now) == DateText.day(date(1, 8), now: now))
        #expect(DateText.short(date(1, 8, year: 2025), now: now).contains("2025"))
    }

    @Test func groupsFollowTheCalendar() {
        #expect(DateText.group(date(23, 0), now: now) == String(localized: "今天"))
        #expect(DateText.group(date(22, 23), now: now) == String(localized: "昨天"))
        #expect(DateText.group(date(17, 8), now: now) == String(localized: "近 7 天"))
        #expect(DateText.group(date(16, 8), now: now) == String(localized: "更早"))
    }

    @Test func tonightStartsAtSix() {
        #expect(DateText.future(date(23, 20), now: now).hasPrefix(String(localized: "今晚")))
        #expect(DateText.future(date(23, 14), now: now).hasPrefix(String(localized: "今天")))
        #expect(DateText.future(date(24, 9), now: now).hasPrefix(String(localized: "明天")))
    }

    @Test func millisecondsKeepTheMoment() {
        #expect(Date(ms: 1_766_454_060_123).ms == 1_766_454_060_123)
    }
}
