import SwiftUI

/// The fields of the forms that add, repair and back up mailboxes, for moving between them.
enum EntryField: Hashable {
    case address, secret, incoming, incomingPort, outgoing, outgoingPort, loginName
    case folder, user, webPassword, passphrase
    case mailboxName, senderName
}

/// The labels in front of the fields of a page stand in one column. Most languages need more room
/// for them than Chinese does.
@Observable final class LabelColumn {
    private(set) var width: CGFloat = 0

    func makeRoom(for label: CGFloat) { if label > width { width = label } }
}

extension View {
    /// The labels of the fields in this view take the width of the longest.
    func sharesLabelWidth() -> some View { modifier(LabelWidthSharing()) }
}

private struct LabelWidthSharing: ViewModifier {
    @State private var column = LabelColumn()

    func body(content: Content) -> some View { content.environment(column) }
}

/// A cell with a label in front and something to fill in.
struct EntryCell<Content: View>: View {
    var label: Text
    var content: Content
    @Environment(LabelColumn.self) private var shared: LabelColumn?
    @State private var own = LabelColumn()
    @ScaledMetric private var narrowest: CGFloat = 88
    @ScaledMetric private var widest: CGFloat = 122

    init(_ label: Text, @ViewBuilder content: () -> Content) {
        self.label = label
        self.content = content()
    }

    var body: some View {
        let column = shared ?? own
        HStack(spacing: 12) {
            label.font(17).lineLimit(1).minimumScaleFactor(0.8)
                .frame(width: min(max(narrowest, column.width), widest), alignment: .leading)
                .background {
                    label.font(17).fixedSize().hidden()
                        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { column.makeRoom(for: $0) }
                }
                .accessibilityHidden(true)
            content
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 9)
        .frame(minHeight: 52)
        .contentShape(.rect)
    }
}

/// A labelled text field that knows its place in a form. A tap anywhere on the cell starts typing.
struct EntryTextCell: View {
    enum Kind { case name, address, user, host, machine }

    var label: Text
    var prompt: Text
    @Binding var text: String
    var kind: Kind
    var field: EntryField
    var focus: FocusState<EntryField?>.Binding
    var submit: SubmitLabel
    var onSubmit: () -> Void

    init(
        _ label: Text, text: Binding<String>, prompt: Text, kind: Kind = .machine, field: EntryField,
        focus: FocusState<EntryField?>.Binding, submit: SubmitLabel = .next, onSubmit: @escaping () -> Void
    ) {
        self.label = label
        self.prompt = prompt
        _text = text
        self.kind = kind
        self.field = field
        self.focus = focus
        self.submit = submit
        self.onSubmit = onSubmit
    }

    var body: some View {
        EntryCell(label) {
            TextField(text: $text, prompt: prompt.foregroundStyle(.ink4)) { label }
                .accessibilityLabel(label)
                .font(17)
                .focused(focus, equals: field)
                .submitLabel(submit)
                .onSubmit(onSubmit)
                .keyboardType(kind == .address || kind == .user ? .emailAddress : kind == .host ? .URL : .default)
                .textContentType(kind == .address ? .emailAddress : kind == .user ? .username : nil)
                .textInputAutocapitalization(kind == .name ? .words : .never)
                .autocorrectionDisabled(kind != .name)
        }
        .onTapGesture { focus.wrappedValue = field }
    }
}

/// A field for a password or a code: hidden, with an eye to check what was typed, and a button
/// that pastes what was copied on the way here.
struct SecretCell: View {
    var label: Text
    var prompt: Text
    @Binding var text: String
    /// Set when something was copied on the way here, probably the password.
    var clipboard: ClipboardWatch?
    var field: EntryField
    /// Stands beside another one. iOS takes two hidden fields for a new password and its
    /// repetition, and writes the same into both, unless each of them is said to be a code.
    var isOneOfSeveral: Bool
    var focus: FocusState<EntryField?>.Binding
    var submit: SubmitLabel
    var onSubmit: () -> Void
    @State private var isRevealed = false
    @Environment(\.scenePhase) private var scenePhase

    init(
        _ label: Text, text: Binding<String>, prompt: Text, clipboard: ClipboardWatch? = nil, field: EntryField = .secret,
        isOneOfSeveral: Bool = false, focus: FocusState<EntryField?>.Binding, submit: SubmitLabel = .done, onSubmit: @escaping () -> Void
    ) {
        self.label = label
        self.prompt = prompt
        _text = text
        self.clipboard = clipboard
        self.field = field
        self.isOneOfSeveral = isOneOfSeveral
        self.focus = focus
        self.submit = submit
        self.onSubmit = onSubmit
    }

    var body: some View {
        EntryCell(label) {
            input
                .accessibilityLabel(label)
                .font(17)
                .focused(focus, equals: field)
                .submitLabel(submit)
                .onSubmit(onSubmit)
                .textContentType(isOneOfSeveral ? .oneTimeCode : .password)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            if let clipboard, clipboard.hasNews {
                PasteButton(payloadType: String.self) { strings in
                    text = strings.first?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                    clipboard.forget()
                }
                .labelStyle(.titleOnly)
                .buttonBorderShape(.capsule)
                .controlSize(.small)
                .tint(.brand)
            } else if !text.isEmpty {
                Button {
                    let wasFocused = focus.wrappedValue == field
                    isRevealed.toggle()
                    if wasFocused { focus.wrappedValue = field }
                } label: {
                    Image(systemName: isRevealed ? "eye.slash" : "eye")
                        .font(.system(size: 16))
                        .foregroundStyle(.ink3)
                        .frame(width: 28, height: 34)
                        .contentShape(.rect.inset(by: -8))
                }
                .buttonStyle(.pressable)
                .accessibilityLabel(isRevealed ? "隐藏密码" : "显示密码")
            }
        }
        .onTapGesture { focus.wrappedValue = field }
        .onChange(of: text.isEmpty) { if text.isEmpty { isRevealed = false } }
        .onChange(of: scenePhase) { if scenePhase == .active { clipboard?.look() } }
    }

    @ViewBuilder private var input: some View {
        if isRevealed {
            TextField(text: $text, prompt: prompt.foregroundStyle(.ink4)) { label }
        } else {
            SecureField(text: $text, prompt: prompt.foregroundStyle(.ink4)) { label }
        }
    }
}

/// Notices when something was copied outside this page: on the page of the mail service, or in
/// another app. It looks at the clipboard's counter only, never at what is on it.
@Observable final class ClipboardWatch {
    private(set) var hasNews = false
    @ObservationIgnored private var seen: Int?

    /// `includingEarlier`: what was copied before this page opened counts as well.
    init(includingEarlier: Bool = false) {
        if includingEarlier { look() } else { seen = UIPasteboard.general.changeCount }
    }

    func look() { hasNews = UIPasteboard.general.changeCount != seen && UIPasteboard.general.hasStrings }

    func forget() {
        seen = UIPasteboard.general.changeCount
        hasNews = false
    }
}

/// An address: what stands before the "@" and, behind it, the service's domains to choose from.
struct AddressCell: View {
    @Binding var draft: AddressDraft
    var focus: FocusState<EntryField?>.Binding
    var onSubmit: () -> Void

    var body: some View {
        EntryCell(Text(Words.address)) {
            TextField(text: $draft.text, prompt: prompt.foregroundStyle(.ink4)) { Text(Words.address) }
                .accessibilityLabel(Text(Words.address))
                .font(17)
                .focused(focus, equals: .address)
                .submitLabel(.next)
                .onSubmit(onSubmit)
                .keyboardType(.emailAddress)
                .textContentType(.emailAddress)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            if let suffix = draft.suffix {
                Menu {
                    Picker(selection: Binding { suffix } set: { draft.choose($0) }) {
                        ForEach(draft.domains, id: \.self) { Text(verbatim: "@\($0)").tag($0) }
                    } label: {
                        Text("邮箱后缀")
                    }
                    .pickerStyle(.inline)
                    .labelsHidden()
                    Button("其他域名…") {
                        draft.writeOut()
                        focus.wrappedValue = .address
                    }
                } label: {
                    HStack(spacing: 4) {
                        Text(verbatim: "@\(suffix)").font(17).lineLimit(1)
                        Image(systemName: "chevron.up.chevron.down").font(.system(size: 11, weight: .medium))
                    }
                    .foregroundStyle(.ink2)
                    .contentShape(.rect.inset(by: -10))
                }
                .buttonStyle(.plain)
                .fixedSize()
                .accessibilityLabel(Text("邮箱后缀"))
                .accessibilityValue(Text(verbatim: suffix))
            }
        }
        .onTapGesture { focus.wrappedValue = .address }
    }

    private var prompt: Text { draft.suffix == nil ? Text(verbatim: "name@example.com") : Text("用户名") }
}
