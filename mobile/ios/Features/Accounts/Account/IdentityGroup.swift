import SwiftUI

/// What the mailbox is called here, who its mail comes from, and the group it stands in.
/// Everything is saved as soon as typing ends.
struct IdentityGroup: View {
    var account: Account
    @Environment(AppModel.self) private var app
    @State private var name = ""
    @State private var sender = ""
    /// What was saved last, until the mailbox comes back with it.
    @State private var sent: MailboxProfile?
    @State private var newGroup = ""
    @State private var asksForGroup = false
    @FocusState private var focus: EntryField?

    var body: some View {
        let saved = profile
        CellGroup(Text("身份")) {
            EntryTextCell(
                Text("名称"), text: $name, prompt: Text(verbatim: account.displayName.isEmpty ? account.email : account.displayName),
                kind: .name, field: .mailboxName, focus: $focus, submit: .done
            ) { focus = nil }
            EntryTextCell(
                Text("发件人"), text: $sender, prompt: Text("收件人看到的名字"), kind: .name, field: .senderName, focus: $focus, submit: .done
            ) { focus = nil }
            MenuCell(Text("分组"), value: saved.group.isEmpty ? Text("不分组") : Text(verbatim: saved.group)) {
                Picker(selection: Binding { saved.group } set: { save(group: $0) }) {
                    Text("不分组").tag("")
                    ForEach(groups(besides: saved.group), id: \.self) { Text(verbatim: $0).tag($0) }
                } label: {
                    Text("分组")
                }
                .pickerStyle(.inline)
                .labelsHidden()
                Button("新分组…", systemImage: "plus") {
                    newGroup = ""
                    asksForGroup = true
                }
            }
        }
        .onChange(of: saved, initial: true) { old, new in
            // A name that is being typed stays as it is.
            if focus != .mailboxName || old.alias != new.alias { name = new.alias }
            if focus != .senderName || old.displayName != new.displayName { sender = new.displayName }
            sent = nil
        }
        .onChange(of: focus) { left, _ in if left != nil { save() } }
        .onDisappear { save() }
        .alert("新分组", isPresented: $asksForGroup) {
            TextField("名称", text: $newGroup)
            Button("取消", role: .cancel) {}
            Button("完成") { save(group: newGroup) }
        } message: {
            Text("同一组的邮箱会排在一起。")
        }
    }

    private var profile: MailboxProfile {
        let place = app.settings.accountOrganization?[account.id]
        let sender = account.displayName == account.email ? "" : account.displayName
        return MailboxProfile(displayName: sender, signature: account.signature, alias: place?.alias ?? "", group: place?.group ?? "")
    }

    /// Those in use, and two that most people want.
    private func groups(besides current: String) -> [String] {
        let used = (app.settings.accountOrganization ?? [:]).values.map(\.group) + [current]
        let usual = [String(localized: "个人"), String(localized: "工作")]
        return usual + Set(used).subtracting(usual + [""]).sorted()
    }

    private func save(group: String? = nil) {
        func tidy(_ text: String, _ longest: Int) -> String { String(text.trimmingCharacters(in: .whitespacesAndNewlines).prefix(longest)) }
        let before = sent ?? profile
        var after = before
        after.alias = tidy(name, 60)
        after.displayName = tidy(sender, 200)
        if let group { after.group = tidy(group, 40) }
        guard after != before else { return }
        sent = after
        app.attempt {
            do {
                try await app.core.editProfile(account.id, from: stored(before), to: stored(after))
            } catch {
                sent = nil
                name = profile.alias
                sender = profile.displayName
                throw error
            }
            await app.reload()
        }
    }

    /// The mail code keeps the address in place of an empty sender name.
    private func stored(_ profile: MailboxProfile) -> MailboxProfile {
        var stored = profile
        if stored.displayName.isEmpty { stored.displayName = account.displayName.isEmpty ? "" : account.email }
        return stored
    }
}
