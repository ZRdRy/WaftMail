import SwiftUI

/// The servers of a mailbox, to fill in or to correct.
struct ServerFields: View {
    @Binding var servers: ServerDraft
    /// Signs in unless another name is given.
    var address: String
    var focus: FocusState<EntryField?>.Binding
    var onSubmit: () -> Void

    var body: some View {
        CellGroup(Text("服务器"), footer: servers.usesPop3 ? Text("POP3 收信时，已读、归档和删除只在这台手机上生效，服务器上的邮件不动。") : nil) {
            Picker(selection: $servers.usesPop3) {
                Text(verbatim: "IMAP").tag(false)
                Text(verbatim: "POP3").tag(true)
            } label: {
                Text("收信协议")
            }
            .pickerStyle(.segmented)
            .padding(.horizontal, 16)
            .frame(minHeight: 52)
            .sensoryFeedback(.selection, trigger: servers.usesPop3)
            ServerHostCell(
                Text("收信"), server: $servers.incoming, prompt: servers.usesPop3 ? "pop.example.com" : "imap.example.com",
                field: .incoming, focus: focus
            ) {
                focus.wrappedValue = servers.incoming.isUsualPort ? (servers.isReceiveOnly ? .loginName : .outgoing) : .incomingPort
            }
            if !servers.incoming.isUsualPort { ServerPortCell(server: $servers.incoming, field: .incomingPort, focus: focus) }
            if !servers.isReceiveOnly {
                ServerHostCell(Text("发信"), server: $servers.smtp, prompt: "smtp.example.com", field: .outgoing, focus: focus) {
                    focus.wrappedValue = servers.smtp.isUsualPort ? .loginName : .outgoingPort
                }
                if !servers.smtp.isUsualPort { ServerPortCell(server: $servers.smtp, field: .outgoingPort, focus: focus) }
            }
            EntryTextCell(
                Text("用户名"), text: $servers.loginName, prompt: address.isEmpty ? Text("和邮箱地址一样") : Text(verbatim: address),
                field: .loginName, focus: focus, submit: .go, onSubmit: onSubmit
            )
            ToggleCell(Text("只收信，不发信"), isOn: $servers.isReceiveOnly.animation(Motion.standard))
        }
        .onChange(of: focus.wrappedValue) { left, _ in
            // The two usually stand side by side under names that differ in one word.
            if left == .incoming, servers.smtp.host.isEmpty, !servers.incoming.trimmedHost.isEmpty {
                servers.smtp.host = ServerDraft.usualOutgoingHost(beside: servers.incoming.trimmedHost)
            }
        }
    }
}

/// The name of a server and, behind it, the port with its kind of encryption.
struct ServerHostCell: View {
    var label: Text
    @Binding var server: ServerDraft.Server
    var prompt: String
    var field: EntryField
    var focus: FocusState<EntryField?>.Binding
    var onSubmit: () -> Void

    init(
        _ label: Text, server: Binding<ServerDraft.Server>, prompt: String, field: EntryField, focus: FocusState<EntryField?>.Binding,
        onSubmit: @escaping () -> Void
    ) {
        self.label = label
        _server = server
        self.prompt = prompt
        self.field = field
        self.focus = focus
        self.onSubmit = onSubmit
    }

    var body: some View {
        EntryCell(label) {
            TextField(text: $server.host, prompt: Text(verbatim: prompt).foregroundStyle(.ink4)) { label }
                .accessibilityLabel(label)
                .font(17)
                .focused(focus, equals: field)
                .submitLabel(.next)
                .onSubmit(onSubmit)
                .keyboardType(.URL)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            Menu {
                Picker(selection: choice) {
                    ForEach(ServerDraft.Security.allCases, id: \.self) { security in
                        Text(verbatim: "\(ServerDraft.Server.usualPort(server.role, security)) · \(security.name)").tag(Optional(security))
                    }
                } label: {
                    Text("端口")
                }
                .pickerStyle(.inline)
                .labelsHidden()
                Button("其他端口…") {
                    withAnimation(Motion.standard) { server.port = "" }
                    focus.wrappedValue = field == .incoming ? .incomingPort : .outgoingPort
                }
            } label: {
                HStack(spacing: 4) {
                    if server.isUsualPort { Text(verbatim: server.port).font(17).monospacedDigit() }
                    Image(systemName: "chevron.up.chevron.down").font(.system(size: 11, weight: .medium))
                }
                .foregroundStyle(.ink2)
                .contentShape(.rect.inset(by: -10))
            }
            .buttonStyle(.plain)
            .fixedSize()
            .accessibilityLabel(Text("端口"))
            .accessibilityValue(Text(verbatim: "\(server.port) \(server.security.name)"))
        }
        .onTapGesture { focus.wrappedValue = field }
    }

    private var choice: Binding<ServerDraft.Security?> {
        Binding { server.isUsualPort ? server.security : nil } set: { security in
            if let security { withAnimation(Motion.standard) { server.useUsualPort(security) } }
        }
    }
}

/// A port of its own, with the kind of encryption that nobody can guess then.
struct ServerPortCell: View {
    @Binding var server: ServerDraft.Server
    var field: EntryField
    var focus: FocusState<EntryField?>.Binding

    var body: some View {
        EntryCell(Text("端口")) {
            TextField(text: $server.port, prompt: Text(verbatim: "1–65535").foregroundStyle(.ink4)) { Text("端口") }
                .accessibilityLabel("端口")
                .font(17)
                .monospacedDigit()
                .focused(focus, equals: field)
                .keyboardType(.numberPad)
            Picker(selection: $server.security) {
                ForEach(ServerDraft.Security.allCases, id: \.self) { Text(verbatim: $0.name).tag($0) }
            } label: {
                Text("加密方式")
            }
            .pickerStyle(.segmented)
            .fixedSize()
        }
        .onTapGesture { focus.wrappedValue = field }
    }
}
