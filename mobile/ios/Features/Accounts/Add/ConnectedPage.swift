import SwiftUI

/// The mailbox is there and mail is coming in: how much of it to keep, and whether to be told.
struct ConnectedPage: View {
    var model: AddMailboxModel
    @Environment(AppModel.self) private var app
    @State private var notifies = true
    @State private var hasPopped = false
    /// What was chosen when the page opened, to know whether there is more mail to fetch now.
    @State private var firstRange: MailRange?

    var body: some View {
        SheetPage(Text("")) {
            VStack(spacing: 4) {
                Image(systemName: "checkmark")
                    .font(.system(size: 34, weight: .bold))
                    .foregroundStyle(.white)
                    .frame(width: 74, height: 74)
                    .background(.positive, in: .circle)
                    .scaleEffect(hasPopped ? 1 : 0.4)
                    .opacity(hasPopped ? 1 : 0)
                    .padding(.top, 80)
                    .padding(.bottom, 14)
                    .accessibilityHidden(true)
                title.font(24, .semibold).balanced().accessibilityAddTraits(.isHeader)
                if let account = model.added {
                    Text(verbatim: account.email).font(15.5).foregroundStyle(.ink2).lineLimit(1).truncationMode(.middle)
                }
                Text("先收最近的邮件，更早的在后台慢慢下载。").font(15.5).foregroundStyle(.ink2).balanced()
            }
            .multilineTextAlignment(.center)
            .padding(.horizontal, 30)
            .padding(.bottom, 30)
            range
            CellGroup { ToggleCell(Text("新邮件通知"), detail: Text("包括一键复制验证码"), isOn: $notifies) }
            VStack(spacing: 8) {
                Button("进入收件箱") { model.showInbox() }.buttonStyle(.wide())
                Button("再添加一个") { model.addAnother() }.buttonStyle(.wide(.plain))
            }
            .padding(.horizontal, 16)
            .padding(.top, 10)
        }
        .navigationBarBackButtonHidden()
        .toolbarVisibility(.hidden, for: .navigationBar)
        .onAppear {
            firstRange = MailRange(days: app.settings.syncWindowDays)
            notifies = app.settings.newMailNotifications
            withAnimation(.spring(response: 0.42, dampingFraction: 0.6)) { hasPopped = true }
        }
        .onDisappear(perform: apply)
    }

    private var title: Text {
        guard let account = model.added, account.provider != .customImap else { return Text("邮箱已连接") }
        let name = String(localized: MailService.of(account.provider).name)
        return name.last?.isASCII == true ? Text("\(name) 已连接") : Text("\(name)已连接")
    }

    private var range: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("保留多久的邮件").font(13, .semibold).foregroundStyle(.ink2).padding(.horizontal, 16).accessibilityAddTraits(.isHeader)
            Picker(selection: Binding { MailRange(days: app.settings.syncWindowDays) } set: { range in
                app.updateSettings { $0.syncWindowDays = range.days }
            }) {
                ForEach(MailRange.choices(saved: app.settings.syncWindowDays)) { Text($0.shortName).tag($0) }
            } label: {
                Text("保留多久的邮件")
            }
            .pickerStyle(.segmented)
            .controlSize(.large)
            .sensoryFeedback(.selection, trigger: app.settings.syncWindowDays)
            Group {
                if app.accounts.count > 1 { Text("所有邮箱都一样。已下载的邮件会保留，随时能改。") } else { Text("已下载的邮件会保留，随时能改。") }
            }
            .font(13)
            .foregroundStyle(.ink3)
            .padding(.horizontal, 16)
        }
        .padding(.horizontal, 16)
        .padding(.bottom, 22)
    }

    /// Puts the choices of this page into effect, however it is left. iOS asks its own question
    /// about notifications once the inbox is on the screen.
    private func apply() {
        if notifies != app.settings.newMailNotifications, let account = model.added {
            if notifies { app.updateSettings { $0.newMailNotifications = true } } else { app.prefs.notifyScopes[account.id] = Prefs.NotifyScope.none }
        }
        // A longer range has more to fetch than the sync that is running knows of.
        if let firstRange, firstRange != MailRange(days: app.settings.syncWindowDays) {
            Task { try? await app.core.sync(accountId: nil) }
        }
    }
}
