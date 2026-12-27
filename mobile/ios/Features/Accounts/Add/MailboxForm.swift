import SwiftUI

/// The page of one service: the address and the password, and how to get that password.
struct MailboxForm: View {
    @Bindable var model: AddMailboxModel
    @FocusState private var focus: EntryField?
    @State private var page: WebPage?
    @State private var clipboard = ClipboardWatch()

    var body: some View {
        SheetPage(Text(model.isOther && !model.signsInOnWeb ? MailService.other.name : model.service.name)) {
            if model.signsInOnWeb {
                WebSignInForm(model: model)
            } else {
                if !model.isOther { LogoTile(provider: model.service.kind).padding(.top, 26).padding(.bottom, 28) }
                fields.padding(.top, model.isOther ? 44 : 0)
                if let issue = model.shownIssue { IssueCard(issue: issue, act: model.resolve).padding(.bottom, 22) }
                if model.offersZohoPlans { zohoPlans }
                if model.showsServers {
                    ServerFields(servers: $model.servers, address: model.address.address, focus: $focus, onSubmit: connect)
                }
                if !model.service.steps.isEmpty { PasswordGuide(service: model.service, open: open) }
                if model.isOther, !model.showsServers, model.shownIssue?.remedy != .editServers {
                    LinkButton(model.servers.incoming.host.isEmpty ? "手动填写服务器" : "修改服务器") {
                        withAnimation(Motion.standard) { model.showsServers = true }
                    }
                    .padding(.top, -10)
                    .padding(.bottom, 14)
                }
                Button("连接", action: connect).buttonStyle(.wide()).disabled(model.isBlocked).padding(.horizontal, 16).padding(.top, 10)
            }
        }
        .servicePage($page) { clipboard.look() }
        .onChange(of: model.address.address) { model.addressChanged() }
        .onChange(of: focus) { left, _ in
            if left == .address { model.addressEntered() }
        }
        .task {
            // Nothing has to be read or fetched before typing here.
            if model.isOther, model.address.isEmpty { focus = .address }
        }
    }

    private var fields: some View {
        VStack(spacing: 0) {
            CellGroup {
                AddressCell(draft: $model.address, focus: $focus) { focus = .secret }
                SecretCell(
                    Text(model.service.secret.label), text: $model.secret, prompt: Text(model.service.secret.name), clipboard: clipboard,
                    focus: $focus, submit: model.showsServers ? .next : .go
                ) {
                    if model.showsServers { focus = .incoming } else { connect() }
                }
            }
            if model.isOther, model.shownIssue == nil, model.search != .idle || !model.showsServers {
                note.padding(.horizontal, 32).padding(.top, -14).padding(.bottom, 22).transition(.opacity)
            }
        }
    }

    /// Where the search for the servers is, or that there will be one.
    @ViewBuilder private var note: some View {
        if model.search == .idle {
            Text("填好地址后，Waft 会自动查找并实际连接收发服务器。")
                .font(13).foregroundStyle(.ink3).frame(maxWidth: .infinity, alignment: .leading)
        } else {
            ServerSearchNote(search: model.search, receivesOnly: model.servers.isReceiveOnly)
        }
    }

    private var zohoPlans: some View {
        CellGroup(footer: Text("不确定就先用第一项，连不上再换。")) {
            MenuCell(Text("邮箱类型"), value: Text(ZohoPlan.using(model.servers).name)) {
                Picker(selection: Binding { ZohoPlan.using(model.servers) } set: { model.useZoho($0) }) {
                    ForEach(ZohoPlan.allCases, id: \.self) { Text($0.name).tag($0) }
                } label: {
                    Text("邮箱类型")
                }
                .pickerStyle(.inline)
                .labelsHidden()
            }
        }
    }

    private func open(_ url: URL) {
        focus = nil
        page = WebPage(url)
    }

    private func connect() { focus = model.connect() }
}

/// How to get the password that lets a mail app in, step by step, and the page where that happens.
struct PasswordGuide: View {
    var service: MailService
    var open: (URL) -> Void

    var body: some View {
        CellGroup(Text(service.secret.heading), footer: service.note.map { Text($0) }) {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(service.steps.enumerated()), id: \.element.id) { index, step in
                    if let page = step.page {
                        Button { open(page) } label: { row(index + 1, step) }.buttonStyle(.pressable(0.98))
                    } else {
                        row(index + 1, step).accessibilityElement(children: .combine)
                    }
                }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 6)
        }
        .padding(.bottom, service.page == nil ? 0 : -10)
        if let page = service.page {
            Button { open(page) } label: { Label { Text(service.pageTitle) } icon: { Image(systemName: "arrow.up.right") } }
                .buttonStyle(.wide(.soft))
                .padding(.horizontal, 16)
                .padding(.bottom, 22)
        }
    }

    private func row(_ number: Int, _ step: MailService.Step) -> some View {
        HStack(spacing: 12) {
            Text(number, format: .number)
                .font(14, .semibold, design: .rounded)
                .foregroundStyle(.brandText)
                .frame(width: 25, height: 25)
                .background(.brandSoft, in: .circle)
            Text(step.text).font(15.5).lineSpacing(2).frame(maxWidth: .infinity, alignment: .leading).multilineTextAlignment(.leading)
            if step.page != nil {
                Image(systemName: "arrow.up.right").font(.system(size: 13, weight: .medium)).foregroundStyle(.ink3)
            }
        }
        .padding(.vertical, 10)
        .contentShape(.rect)
    }
}

/// Signing in on the service's own web page. The password never passes through the app.
private struct WebSignInForm: View {
    var model: AddMailboxModel

    var body: some View {
        let account = model.service.webAccount
        let canSignIn = model.canSignInOnWeb(model.service.kind)
        LogoTile(provider: model.service.kind).padding(.top, 26).padding(.bottom, 16)
        VStack(spacing: 6) {
            Text("用 \(account) 账号登录").font(22, .semibold).accessibilityAddTraits(.isHeader)
            Group {
                if canSignIn {
                    Text("会打开 \(account) 的登录页面。Waft 看不到你的密码。")
                } else {
                    Text("这个版本的 Waft 没有开通 \(account) 登录，暂时加不了这个邮箱。")
                }
            }
            .font(15.5)
            .foregroundStyle(.ink2)
            .lineSpacing(3)
            .balanced()
        }
        .multilineTextAlignment(.center)
        .padding(.horizontal, 30)
        .padding(.bottom, 28)
        if let issue = model.shownIssue { IssueCard(issue: issue, act: model.resolve).padding(.bottom, 22) }
        Group {
            if canSignIn {
                Button("继续") { model.signInOnWeb() }.buttonStyle(.wide())
            } else {
                Button("添加别的邮箱") { model.path = [] }.buttonStyle(.wide(.soft))
            }
            if !model.service.steps.isEmpty {
                LinkButton("改用应用专用密码") { withAnimation(Motion.standard) { model.signInWithPassword() } }.padding(.top, 10)
            }
        }
        .padding(.horizontal, 30)
    }
}
