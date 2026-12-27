import Foundation
import Observation
import SwiftUI

/// The to-do list and what is being done to it. The screen changes first, the mail code follows.
@Observable final class TodosModel {
    /// In the mail code's order: by due date, then the newest. `nil` until it was read.
    private(set) var items: [MailTodo]?
    /// Why there is nothing to show, when reading the list went wrong.
    private(set) var failure: String?
    /// Who wrote the mail each came from, by conversation.
    private(set) var senders: [String: Participant] = [:]
    /// Just ticked: these stay a moment longer, so the tick is seen before the row leaves.
    private(set) var settling: Set<String> = []
    /// Removed ones; the note still offers to bring them back.
    private var removed: Set<String> = []
    private(set) var isScanning = false
    /// The page shows those that are done.
    var showsDone = false
    /// A new one that is being typed.
    var newTitle = ""
    @ObservationIgnored let place = ScrollPlace()

    @ObservationIgnored private var leaving: [String: Task<Void, Never>] = [:]

    var openCount: Int { items?.count { !$0.completed && !removed.contains($0.id) } ?? 0 }

    /// The rows under 待处理 or 已完成.
    func rows(done: Bool) -> [MailTodo] { items?.filter { $0.completed == done && !removed.contains($0.id) } ?? [] }

    func isTicked(_ item: MailTodo) -> Bool { item.completed != settling.contains(item.id) }

    /// Reads the list for the page; what it showed before stays when that fails.
    func refresh(in app: AppModel) async {
        do {
            try await load(in: app)
            failure = nil
        } catch {
            if !Task.isCancelled { failure = error.localizedDescription }
        }
    }

    private func load(in app: AppModel) async throws {
        let list = try await app.core.todos()
        guard !Task.isCancelled else { return }
        withAnimation(items == nil ? nil : Motion.standard) { items = list }
        let unknown = Set(list.compactMap(\.threadId)).subtracting(senders.keys)
        guard !unknown.isEmpty else { return }
        let query = ThreadQuery(folderRole: "all", limit: unknown.count, threadIds: Array(unknown))
        let own = Set(app.accounts.map { $0.email.lowercased() })
        for thread in (try? await app.core.threads(query)) ?? [] {
            senders[thread.id] = thread.participants.first { !own.contains($0.email.lowercased()) } ?? thread.participants.first
        }
    }

    // MARK: One to-do

    /// Ticks it off, or opens it again. A second tap while it is still there takes that back.
    func toggle(_ item: MailTodo, in app: AppModel) {
        Haptic.success()
        if settling.remove(item.id) != nil {
            leaving.removeValue(forKey: item.id)?.cancel()
            return
        }
        settling.insert(item.id)
        leaving[item.id] = Task {
            try? await Task.sleep(for: .milliseconds(360))
            guard !Task.isCancelled else { return }
            leaving[item.id] = nil
            withAnimation(Motion.standard) { _ = settling.remove(item.id) }
            let done = !item.completed
            set([item.id], completed: done, in: app)
            app.toasts.show(done ? "已完成" : "已放回待处理") { [self] in set([item.id], completed: !done, in: app) }
        }
    }

    private func set(_ ids: [String], completed: Bool, in app: AppModel) {
        let before = items
        withAnimation(Motion.standard) {
            for index in (items ?? []).indices where ids.contains(items![index].id) { items![index].completed = completed }
        }
        app.attempt { [self] in
            do {
                for id in ids { try await app.core.setTodo(id, completed: completed) }
            } catch {
                withAnimation(Motion.standard) { items = before }
                throw error
            }
        }
    }

    func rename(_ item: MailTodo, to text: String, in app: AppModel) {
        let title = text.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        guard !title.isEmpty, title != item.title, let index = items?.firstIndex(where: { $0.id == item.id }) else { return }
        items![index].title = title
        app.attempt { [self] in
            do {
                try await app.core.renameTodo(item.id, title)
            } catch {
                if let index = items?.firstIndex(where: { $0.id == item.id }) { items![index].title = item.title }
                throw error
            }
        }
    }

    /// Returns the id of the new one.
    func add(_ title: String, in app: AppModel) async throws -> String {
        let id = try await app.core.addTodo(title)
        try await load(in: app)
        return id
    }

    // MARK: Removing

    /// The mail code removes for good, so it is told only when the note, and with it the way
    /// back, is gone. An open one counts as done until then: it leaves the other pages too.
    func remove(_ list: [MailTodo], note: LocalizedStringResource, in app: AppModel) {
        let ids = list.map(\.id), open = list.filter { !$0.completed }.map(\.id)
        guard !ids.isEmpty else { return }
        Haptic.tap()
        withAnimation(Motion.standard) { removed.formUnion(ids) }
        let core = app.core
        if !open.isEmpty { app.attempt { for id in open { try await core.setTodo(id, completed: true) } } }
        app.toasts.show(note, icon: "trash") { [self] in
            withAnimation(Motion.standard) { removed.subtract(ids) }
            if !open.isEmpty { set(open, completed: false, in: app) }
        } onEnd: {
            app.attempt { for id in ids { try await core.setTodo(id, completed: nil) } }
        }
    }

    // MARK: Looking in the mail

    /// Has the AI look for to-dos in the inbox mail of the last hours or days.
    func scan(in app: AppModel) {
        guard !isScanning else { return }
        isScanning = true
        Haptic.tap()
        let hours = app.settings.todoScanHours
        app.toasts.show(hours > 48 ? "正在看最近 \(hours / 24) 天的来信…" : "正在看最近 \(hours) 小时的来信…", icon: "sparkles", seconds: 6)
        app.attempt { [self] in
            defer { isScanning = false }
            let before = Set((items ?? []).map(\.id))
            _ = try await app.core.scanTodos()
            try await load(in: app)
            let added = (items ?? []).filter { !before.contains($0.id) && !$0.completed }.map(\.id)
            guard !added.isEmpty else { return app.toasts.show("没有新的待办", icon: "checklist") }
            app.toasts.show("提取到 \(added.count) 项待办", icon: "checklist") { [self] in
                withAnimation(Motion.standard) { removed.formUnion(added) }
                app.attempt { for id in added { try await app.core.setTodo(id, completed: nil) } }
            }
        }
    }
}
