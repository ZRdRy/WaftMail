import SwiftUI

/// Asks when conversations should come back to the top of the inbox.
struct SnoozeSheet: View {
    let threads: [ThreadSummary]
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var choices = SnoozeChoice.now()
    @State private var last: Date?
    /// Set once the user wants a time of their own.
    @State private var time: Date?

    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(Text("稍后处理"), closeIcon: time == nil ? "xmark" : "chevron.left", onClose: time == nil ? nil : { show(nil) })
            if let time { picker(time) } else { tiles }
        }
        .padding(.bottom, 12)
        .fittedSheet()
        .task {
            guard let saved = try? await app.core.value("snooze.last"), let ms = Int(saved) else { return }
            let date = Date(ms: ms)
            if date.timeIntervalSinceNow > 300, !choices.contains(where: { abs($0.date.timeIntervalSince(date)) < 60 }) { last = date }
        }
    }

    private var tiles: some View {
        VStack(spacing: 10) {
            Text("到时间会回到收件箱最上面，并提醒你。")
                .font(15)
                .foregroundStyle(.ink2)
                .balanced()
                .padding(.horizontal, 8)
                .padding(.bottom, 4)
            Grid(horizontalSpacing: 10, verticalSpacing: 10) {
                ForEach(Array(stride(from: 0, to: cells.count, by: 3)), id: \.self) { start in
                    GridRow { ForEach(cells[start..<min(start + 3, cells.count)]) { tile($0) } }
                }
            }
            if let last { lastUsed(last) }
        }
        .padding(.horizontal, 16)
    }

    /// The times on offer, and the way to any other.
    private var cells: [SnoozeCell] {
        choices.map { choice in
            SnoozeCell(id: choice.icon, name: choice.name, icon: choice.icon, detail: choice.detail) { snooze(until: choice.date) }
        } + [SnoozeCell(id: "other", name: "选个时间", icon: "calendar.badge.clock", detail: String(localized: "日期和钟点")) {
            show(choices.first { $0.icon == "sun.max" }?.date ?? .now.addingTimeInterval(3600))
        }]
    }

    private func tile(_ cell: SnoozeCell) -> some View {
        Button(action: cell.run) {
            VStack(spacing: 0) {
                Image(systemName: cell.icon).font(.system(size: 22)).foregroundStyle(.brand).frame(height: 27)
                Text(cell.name).font(15.5, .semibold).foregroundStyle(.ink).padding(.top, 8)
                Text(verbatim: cell.detail).font(13).monospacedDigit().foregroundStyle(.ink3).padding(.top, 3)
            }
            .lineLimit(1)
            .minimumScaleFactor(0.7)
            .padding(.top, 15)
            .padding(.horizontal, 6)
            .padding(.bottom, 13)
            .frame(maxWidth: .infinity)
            .background(.sheetCard, in: .rect(cornerRadius: 24, style: .continuous))
        }
        .buttonStyle(.pressable)
        .accessibilityElement(children: .combine)
    }

    /// The time chosen for other mail, for one that belongs with it.
    private func lastUsed(_ date: Date) -> some View {
        Button { snooze(until: date) } label: {
            HStack(spacing: 10) {
                Image(systemName: "clock.arrow.circlepath").font(.system(size: 18)).foregroundStyle(.brand)
                Text("和上次一样").font(15.5, .semibold).foregroundStyle(.ink)
                Spacer(minLength: 8)
                Text(DateText.future(date)).font(15).monospacedDigit().foregroundStyle(.ink3)
            }
            .lineLimit(1)
            .padding(.horizontal, 18)
            .frame(minHeight: 52)
            .background(.sheetCard, in: .rect(cornerRadius: 24, style: .continuous))
        }
        .buttonStyle(.pressable(0.97))
        .accessibilityElement(children: .combine)
    }

    private func picker(_ time: Date) -> some View {
        VStack(spacing: 14) {
            DatePicker("回到收件箱的时间", selection: Binding { time } set: { self.time = $0 }, in: Date.now.addingTimeInterval(60)...)
                .datePickerStyle(.wheel)
                .labelsHidden()
            Button("确定") { snooze(until: time) }.buttonStyle(.wide())
        }
        .padding(.horizontal, 16)
    }

    private func show(_ time: Date?) { withAnimation(Motion.standard) { self.time = time } }

    private func snooze(until date: Date) {
        // The sheet may have been open for a while.
        guard date > .now else {
            choices = SnoozeChoice.now()
            app.toasts.show("这个时间已经过了", icon: "exclamationmark.circle")
            return
        }
        dismiss()
        app.mail.snooze(threads, until: date)
    }
}

private struct SnoozeCell: Identifiable {
    var id: String
    var name: LocalizedStringResource
    var icon: String
    var detail: String
    var run: () -> Void
}

/// A time to come back at, named as it really is: after eight in the evening, "tonight" is
/// tomorrow's.
struct SnoozeChoice: Equatable {
    var name: LocalizedStringResource
    var icon: String
    var date: Date
    /// The clock time, with the weekday where the name leaves it open.
    var detail: String

    static func now(_ now: Date = .now) -> [SnoozeChoice] {
        let calendar = Calendar.current
        let today = calendar.startOfDay(for: now)
        func at(_ day: Int, _ hour: Int) -> Date {
            let date = calendar.date(byAdding: .day, value: day, to: today) ?? now
            return calendar.date(bySettingHour: hour, minute: 0, second: 0, of: date) ?? date
        }
        // 0 is Monday, whatever day the region starts its weeks on.
        let weekday = (calendar.component(.weekday, from: now) + 5) % 7
        let evening = at(0, 20) > now ? at(0, 20) : at(1, 20)
        let morning = at(0, 9) > now ? at(0, 9) : at(1, 9)
        let saturday = at(5 - weekday, 10) > now ? at(5 - weekday, 10) : at(12 - weekday, 10)
        let choices = [
            SnoozeChoice(name: "1 小时后", icon: "timer", date: now.addingTimeInterval(3600), withDay: false),
            SnoozeChoice(name: calendar.isDate(evening, inSameDayAs: now) ? "今晚" : "明晚", icon: "moon", date: evening, withDay: false),
            SnoozeChoice(name: calendar.isDate(morning, inSameDayAs: now) ? "今天早上" : "明天早上", icon: "sun.max", date: morning, withDay: false),
            SnoozeChoice(name: weekday < 6 && saturday == at(5 - weekday, 10) ? "本周六" : "下周六", icon: "cup.and.saucer", date: saturday, withDay: true),
            SnoozeChoice(name: "下周一", icon: "briefcase", date: at(7 - weekday, 9), withDay: true),
        ]
        // On a Sunday, tomorrow morning and next Monday are the same.
        return choices.enumerated().filter { index, choice in !choices[..<index].contains { $0.date == choice.date } }.map(\.element)
    }

    private init(name: LocalizedStringResource, icon: String, date: Date, withDay: Bool) {
        self.name = name
        self.icon = icon
        self.date = date
        detail = withDay ? "\(date.formatted(.dateTime.weekday(.abbreviated))) \(DateText.time(date))" : DateText.time(date)
    }
}
