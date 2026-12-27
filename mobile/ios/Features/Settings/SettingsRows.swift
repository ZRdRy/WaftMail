import SwiftUI

/// A row that leads to another page of the settings.
struct SettingsPageRow: View {
    var title: Text
    var value: Text?
    var tile: TileIcon?
    var page: SettingsPage
    @Environment(AppModel.self) private var app
    @Environment(\.page) private var here

    init(_ title: Text, value: Text? = nil, tile: TileIcon? = nil, page: SettingsPage) {
        self.title = title
        self.value = value
        self.tile = tile
        self.page = page
    }

    var body: some View {
        Button { app.router.push(.settings(page), from: here) } label: {
            if let tile {
                Cell(title) { tile } trailing: { CellValue(value) }
            } else {
                Cell(title) { CellValue(value) }
            }
        }
        .buttonStyle(.cell)
        .marked(here == .settings(.root) && app.router.standsBeside(.settings(page)))
        .containerValue(\.cellInset, tile == nil ? 16 : 58)
    }
}

extension Router {
    /// The settings page that is open beside the first one; until one is chosen, it is that of the general ones.
    func standsBeside(_ page: Route) -> Bool { isSideBySide && (opened.first ?? .settings(.general)) == page }
}

/// A row that does something, or leads out of the app.
struct SettingsActionRow<Trailing: View>: View {
    var title: Text
    var color: Color
    var action: () -> Void
    var trailing: Trailing
    @Environment(\.isEnabled) private var isEnabled

    init(_ title: Text, color: Color = .brandText, action: @escaping () -> Void, @ViewBuilder trailing: () -> Trailing) {
        self.title = title
        self.color = color
        self.action = action
        self.trailing = trailing()
    }

    var body: some View {
        Button(action: action) {
            Cell(title.foregroundStyle(isEnabled ? color : .ink4)) { trailing }
        }
        .buttonStyle(.cell)
    }
}

extension SettingsActionRow where Trailing == EmptyView {
    init(_ title: Text, color: Color = .brandText, action: @escaping () -> Void) {
        self.init(title, color: color, action: action) { EmptyView() }
    }
}

extension View {
    /// Swiping a row of a list to the left offers to delete it.
    func swipeToDelete(_ title: LocalizedStringKey = "删除", perform delete: @escaping () -> Void) -> some View {
        swipeActions {
            Button(title, systemImage: "trash", role: .destructive, action: delete).labelStyle(.iconOnly).tint(SwipeAction.trash.tint)
        }
    }
}

/// One of the choices of a menu or a segmented control.
struct SettingsChoice<Value: Hashable>: Identifiable {
    var value: Value
    var name: Text
    var id: Value { value }

    init(_ value: Value, _ name: Text) {
        self.value = value
        self.name = name
    }
}

/// A row whose value is chosen from a menu.
struct SettingsMenuRow<Value: Hashable>: View {
    var title: Text
    /// What the row says is chosen, when that is not the name of the choice.
    var shown: Text?
    var choices: [SettingsChoice<Value>]
    @Binding var selection: Value

    init(_ title: Text, shown: Text? = nil, choices: [SettingsChoice<Value>], selection: Binding<Value>) {
        self.title = title
        self.shown = shown
        self.choices = choices
        _selection = selection
    }

    var body: some View {
        Menu {
            Picker(selection: $selection) {
                ForEach(choices) { $0.name.tag($0.value) }
            } label: {
                title
            }
            .pickerStyle(.inline)
            .labelsHidden()
        } label: {
            Cell(title) { CellValue(shown ?? chosen, mark: .choice) }.foregroundStyle(.ink)
        }
        .buttonStyle(.cell)
        .sensoryFeedback(.selection, trigger: selection)
        .accessibilityElement(children: .combine)
    }

    private var chosen: Text? { choices.first { $0.value == selection }?.name }
}

/// A row that is a segmented control.
struct SettingsSegmentRow<Value: Hashable>: View {
    var title: Text
    var choices: [SettingsChoice<Value>]
    @Binding var selection: Value

    init(_ title: Text, choices: [SettingsChoice<Value>], selection: Binding<Value>) {
        self.title = title
        self.choices = choices
        _selection = selection
    }

    var body: some View {
        Picker(selection: $selection) {
            ForEach(choices) { $0.name.tag($0.value) }
        } label: {
            title
        }
        .pickerStyle(.segmented)
        .padding(.horizontal, 16)
        .padding(.vertical, 9)
        .frame(minHeight: 52)
        .sensoryFeedback(.selection, trigger: selection)
    }
}

/// A labelled text field. A page takes what was typed when editing ends, which it learns from
/// its own focus state.
struct SettingsFieldRow: View {
    enum Kind: Equatable {
        case words, machine, address
        /// Once kept it is never shown again: dots stand for it.
        case secret(isKept: Bool)
    }

    var title: Text
    var prompt: Text
    @Binding var text: String
    var kind: Kind
    @FocusState private var isFocused: Bool
    @ScaledMetric private var labelWidth: CGFloat = 88

    init(_ title: Text, text: Binding<String>, prompt: Text, kind: Kind = .machine) {
        self.title = title
        self.prompt = prompt
        _text = text
        self.kind = kind
    }

    private var isKept: Bool { kind == .secret(isKept: true) }

    var body: some View {
        HStack(spacing: 12) {
            title.font(17).frame(minWidth: labelWidth, alignment: .leading).accessibilityHidden(true)
            field
                .font(17)
                .focused($isFocused)
                .submitLabel(.done)
                .autocorrectionDisabled(kind != .words)
                .textInputAutocapitalization(kind == .words ? .words : .never)
                .keyboardType(kind == .address ? .URL : .default)
                .accessibilityLabel(title)
                .accessibilityHint(isKept ? Text("已经存了一个密钥，填新的会替换它") : Text(verbatim: ""))
                .overlay(alignment: .leading) { if isKept, text.isEmpty { dots } }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 9)
        .frame(minHeight: 52)
        .contentShape(.rect)
        .onTapGesture { isFocused = true }
    }

    @ViewBuilder private var field: some View {
        if case .secret = kind {
            SecureField(text: $text, prompt: isKept ? Text(verbatim: "") : prompt) { title }
        } else {
            TextField(text: $text, prompt: prompt) { title }
        }
    }

    /// As large as those of a secret being typed.
    private var dots: some View {
        HStack(spacing: 2.8) { ForEach(0..<12) { _ in Circle().fill(.ink).frame(width: 7.5, height: 7.5) } }
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }
}

/// Text of several lines: a signature, a rule, a wish.
struct SettingsTextRow: View {
    var title: Text
    var prompt: Text
    @Binding var text: String

    init(_ title: Text, text: Binding<String>, prompt: Text) {
        self.title = title
        self.prompt = prompt
        _text = text
    }

    var body: some View {
        ZStack(alignment: .topLeading) {
            // The field's own prompt would be cut off after one line.
            if text.isEmpty { prompt.foregroundStyle(.ink4).allowsHitTesting(false).accessibilityHidden(true) }
            TextField(text: $text, prompt: Text(verbatim: ""), axis: .vertical) { title }
                .lineLimit(2...)
                .accessibilityLabel(title)
                .accessibilityHint(text.isEmpty ? prompt : Text(verbatim: ""))
        }
        .font(16)
        .lineSpacing(3.5)
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .frame(minHeight: 70, alignment: .topLeading)
    }
}
