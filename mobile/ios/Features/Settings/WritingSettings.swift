import SwiftUI

/// Sending, the names and signatures of the mailboxes, and texts to use again.
struct WritingSettings: View {
    @Environment(AppModel.self) private var app
    @State private var editing: SettingsEntry?

    var body: some View {
        @Bindable var prefs = app.prefs
        SettingsList("撰写与签名") {
            SettingsSection(Text("撤销发送"), footer: Text("点发送后先等几秒，这段时间里可以收回来。")) {
                SettingsSegmentRow(Text("撤销发送"), choices: [
                    SettingsChoice(0, Text("立即发送")), SettingsChoice(5, Text("5 秒")), SettingsChoice(10, Text("10 秒")),
                ], selection: app.binding(\.sendDelaySeconds))
            }
            SettingsSection {
                if senders.count > 1 {
                    SettingsMenuRow(Text("默认从哪个邮箱发"), choices: fromChoices, selection: Binding {
                        senders.contains { $0.id == prefs.defaultFrom } ? prefs.defaultFrom : nil
                    } set: { prefs.defaultFrom = $0 })
                }
                ToggleCell(Text("自动加上签名"), isOn: $prefs.addsSignature)
            }
            ForEach(senders.filter { !$0.needsReauth }) { account in
                SettingsSection(Text(verbatim: "\(app.name(of: account)) · \(account.email)")) { ProfileRows(account: account) }
            }
            templates
        }
        .sheet(item: $editing) { entry in
            SettingsEntrySheet(entry: entry, prompt: Text("模板内容"), nameLimit: 24) { save($0) } onDelete: { delete(entry.id) }
        }
    }

    private var senders: [Account] { app.accounts.filter { $0.serverConfig.receiveOnly != true } }

    private var fromChoices: [SettingsChoice<String?>] {
        [SettingsChoice(nil, Text("正在看的邮箱"))] + senders.map { SettingsChoice($0.id, Text(verbatim: app.name(of: $0))) }
    }

    // MARK: Templates

    private var templates: some View {
        SettingsSection(Text("模板"), footer: Text("写信时点键盘上方的 ＋ 就能插入。长按可以拖动排序。")) {
            ForEach(app.prefs.templates) { template in
                Button { editing = SettingsEntry(template) } label: { Cell(Text(verbatim: template.name)) }
                    .buttonStyle(.cell)
                    .swipeToDelete { delete(template.id) }
                    .accessibilityActions { moves(of: template.id) }
            }
            .onMove { app.prefs.templates.move(fromOffsets: $0, toOffset: $1) }
            // The desktop app keeps this many.
            if app.prefs.templates.count < 30 {
                SettingsActionRow(Text("新建模板")) { editing = SettingsEntry() }
            }
        }
    }

    /// Reordering without dragging.
    @ViewBuilder private func moves(of id: String) -> some View {
        let at = app.prefs.templates.firstIndex { $0.id == id } ?? 0
        if at > 0 { Button("上移") { app.prefs.templates.swapAt(at, at - 1) } }
        if at + 1 < app.prefs.templates.count { Button("下移") { app.prefs.templates.swapAt(at, at + 1) } }
    }

    private func save(_ entry: SettingsEntry) {
        withAnimation(Motion.standard) {
            if let at = app.prefs.templates.firstIndex(where: { $0.id == entry.id }) {
                var template = app.prefs.templates[at]
                (template.name, template.text) = (entry.name, entry.text)
                app.prefs.templates[at] = template
            } else {
                app.prefs.templates.append(Prefs.Template(id: entry.id, name: entry.name, text: entry.text))
            }
        }
    }

    private func delete(_ id: String) {
        guard let at = app.prefs.templates.firstIndex(where: { $0.id == id }) else { return }
        let template = app.prefs.templates[at]
        withAnimation(Motion.standard) { _ = app.prefs.templates.remove(at: at) }
        app.toasts.show("已删除“\(template.name)”", icon: "trash") {
            withAnimation(Motion.standard) { app.prefs.templates.insert(template, at: min(at, app.prefs.templates.count)) }
        }
    }
}

private extension SettingsEntry {
    init(_ template: Prefs.Template) { self.init(id: template.id, name: template.name, text: template.text, isNew: false) }
}

/// The name others see, and the signature of one mailbox. Saved when editing ends.
private struct ProfileRows: View {
    var account: Account
    @Environment(AppModel.self) private var app
    @State private var name: String
    @State private var signature: String
    /// What was saved last, until the mailbox comes back with it.
    @State private var sent: MailboxProfile?
    @FocusState private var focus: Field?

    private enum Field { case name, signature }

    init(account: Account) {
        self.account = account
        _name = State(initialValue: Self.shown(account.displayName, of: account))
        _signature = State(initialValue: account.signature)
    }

    /// The mail code keeps the address in place of an empty name.
    private static func shown(_ name: String, of account: Account) -> String { name == account.email ? "" : name }

    var body: some View {
        Group {
            SettingsFieldRow(Text("显示名称"), text: $name, prompt: Text(verbatim: account.email), kind: .words).focused($focus, equals: .name)
            SettingsTextRow(Text("签名"), text: $signature, prompt: Text("签名")).focused($focus, equals: .signature)
        }
        .onChange(of: focus) { if focus == nil { save() } }
        .onChange(of: account) { if sent == nil { reset() } }
        .onDisappear(perform: save)
    }

    private var profile: MailboxProfile {
        let names = app.settings.accountOrganization?[account.id]
        return MailboxProfile(displayName: account.displayName, signature: account.signature, alias: names?.alias ?? "", group: names?.group ?? "")
    }

    /// Shows what is kept, but not under the finger of someone who is typing. Asks the app, since
    /// after a save `account` is still the mailbox as it was before.
    private func reset() {
        guard focus == nil, let account = app.accounts.first(where: { $0.id == account.id }) else { return }
        name = Self.shown(account.displayName, of: account)
        signature = account.signature
    }

    private func save() {
        let before = sent ?? profile
        var after = before
        if name != Self.shown(before.displayName, of: account) {
            let typed = name.trimmingCharacters(in: .whitespacesAndNewlines)
            after.displayName = typed.isEmpty ? account.email : typed
        }
        after.signature = signature
        guard after != before else { return }
        sent = after
        app.attempt {
            var problem: Error?
            do { try await app.core.editProfile(account.id, from: before, to: after) } catch { problem = error }
            await app.reload()
            if problem != nil || sent == after {
                sent = nil
                reset()
            }
            if let problem { throw problem }
        }
    }
}
