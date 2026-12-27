import SwiftUI

/// Something with a name and a text that is written once and used again: a template, a quick
/// reply, a tone.
struct SettingsEntry: Identifiable, Equatable {
    var id = UUID().uuidString
    var name = ""
    var text = ""
    var isNew = true
}

/// Edits an entry. The tick keeps the changes; closing leaves everything as it was.
struct SettingsEntrySheet: View {
    var entry: SettingsEntry
    var prompt: Text
    var nameLimit: Int
    var textLimit: Int?
    var onSave: (SettingsEntry) -> Void
    var onDelete: () -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var name: String
    @State private var text: String
    @FocusState private var focus: Field?

    private enum Field { case name, text }

    init(
        entry: SettingsEntry, prompt: Text, nameLimit: Int, textLimit: Int? = nil,
        onSave: @escaping (SettingsEntry) -> Void, onDelete: @escaping () -> Void
    ) {
        self.entry = entry
        self.prompt = prompt
        self.nameLimit = nameLimit
        self.textLimit = textLimit
        self.onSave = onSave
        self.onDelete = onDelete
        _name = State(initialValue: entry.name)
        _text = State(initialValue: entry.text)
    }

    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(entry.isNew ? Text("新建") : Text(verbatim: entry.name)) {
                GlassIconButton("完成", icon: "checkmark", isProminent: true, action: save).disabled(excess != nil)
            }
            ScrollView {
                CellGroup(footer: excess) {
                    SettingsFieldRow(Text("名称"), text: $name, prompt: Text("名称"), kind: .words)
                        .focused($focus, equals: .name)
                        .onSubmit { focus = .text }
                    SettingsTextRow(Text("内容"), text: $text, prompt: prompt).focused($focus, equals: .text)
                }
                if !entry.isNew {
                    Button("删除") {
                        dismiss()
                        onDelete()
                    }
                    .buttonStyle(.wide(.destructiveSoft))
                    .padding(.horizontal, 16)
                }
            }
            .scrollBounceBehavior(.basedOnSize)
            .scrollDismissesKeyboard(.interactively)
        }
        .sheetStyle()
        .presentationDetents([.medium, .large])
        .interactiveDismissDisabled(isChanged)
        .onAppear { if entry.isNew { focus = .name } }
    }

    private var isChanged: Bool { name != entry.name || text != entry.text }

    /// Which part is too long, if one is.
    private var excess: Text? {
        if name.utf16.count > nameLimit { return Text("名称最多 \(nameLimit) 个字").foregroundStyle(.danger) }
        if let textLimit, text.utf16.count > textLimit { return Text("内容最多 \(textLimit) 个字").foregroundStyle(.danger) }
        return nil
    }

    private func save() {
        dismiss()
        var changed = entry
        changed.name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        changed.text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        // Nothing was written: there is nothing to add.
        if entry.isNew, changed.name.isEmpty, changed.text.isEmpty { return }
        if changed.name.isEmpty { changed.name = String(localized: "未命名") }
        if changed != entry { onSave(changed) }
    }
}
