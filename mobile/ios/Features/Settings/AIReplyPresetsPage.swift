import SwiftUI

/// The quick replies and tones the AI offers, and what every reply of it keeps to.
struct AIReplyPresetsPage: View {
    @Environment(AppModel.self) private var app
    @State private var editing: Editing?

    /// A preset on the sheet, and the list it belongs to.
    private struct Editing: Identifiable {
        var list: WritableKeyPath<AiReplySettings, [AiReplyPreset]>
        var entry: SettingsEntry
        var id: String { entry.id }
    }

    private var settings: AiReplySettings { app.settings.aiReply ?? .standard }

    var body: some View {
        SettingsList("AI 回复") {
            SettingsSection(Text("快捷回复"), footer: Text("在“AI 回复”里点一下，就按这段要求起草。长按可以拖动排序。")) {
                rows(of: \.quickReplies)
                add(to: \.quickReplies, Text("添加快捷回复"))
            }
            SettingsSection(Text("语气"), footer: Text("上次用过的会自动成为默认，右滑也能设为默认。")) {
                rows(of: \.tones)
                add(to: \.tones, Text("添加语气"))
            }
            SettingsSection(Text("每次回复都遵守")) {
                SettingsLongText(Text("每次回复都遵守"), saved: Binding { settings.guidance } set: { text in change { $0.guidance = text } },
                                 prompt: Text("例如：落款写“予安”；不用感叹号"), limit: 1000)
            }
            if app.settings.aiReply != nil {
                SettingsSection { SettingsActionRow(Text("恢复默认"), action: restore) }
            }
        }
        .sheet(item: $editing) { editing in
            SettingsEntrySheet(entry: editing.entry, prompt: Text("要 AI 怎么写"), nameLimit: 16, textLimit: 500) { entry in
                save(entry, in: editing.list)
            } onDelete: {
                delete(editing.entry.id, from: editing.list)
            }
        }
    }

    private func rows(of list: WritableKeyPath<AiReplySettings, [AiReplyPreset]>) -> some View {
        ForEach(settings[keyPath: list]) { preset in
            let isDefault = list == \.tones && preset.id == startingTone
            Button { editing = Editing(list: list, entry: SettingsEntry(id: preset.id, name: preset.label, text: preset.prompt, isNew: false)) } label: {
                Cell(Text(verbatim: preset.label), detail: Text(verbatim: preset.prompt)) {
                    HStack(spacing: 10) {
                        if isDefault { CellValue(mark: .tick) }
                        CellValue()
                    }
                }
            }
            .buttonStyle(.cell)
            .accessibilityAddTraits(isDefault ? .isSelected : [])
            .swipeToDelete { delete(preset.id, from: list) }
            // Not in a menu under a long press, which is how a row is dragged to another place.
            .swipeActions(edge: .leading) {
                if list == \.tones, !isDefault {
                    Button("设为默认", systemImage: "checkmark") { change { $0.defaultTone = preset.id } }.tint(.brand)
                }
            }
            .accessibilityActions { moves(of: preset.id, in: list) }
        }
        .onMove { from, to in change { $0[keyPath: list].move(fromOffsets: from, toOffset: to) } }
    }

    private func add(to list: WritableKeyPath<AiReplySettings, [AiReplyPreset]>, _ title: Text) -> some View {
        SettingsActionRow(title) {
            editing = Editing(list: list, entry: SettingsEntry(id: "custom-\(UUID().uuidString.prefix(8).lowercased())"))
        }
    }

    /// The tone a reply starts with: the default while it exists, else the first.
    private var startingTone: String? {
        settings.tones.contains { $0.id == settings.defaultTone } ? settings.defaultTone : settings.tones.first?.id
    }

    /// Reordering without dragging.
    @ViewBuilder private func moves(of id: String, in list: WritableKeyPath<AiReplySettings, [AiReplyPreset]>) -> some View {
        let presets = settings[keyPath: list]
        let at = presets.firstIndex { $0.id == id } ?? 0
        if at > 0 { Button("上移") { change { $0[keyPath: list].swapAt(at, at - 1) } } }
        if at + 1 < presets.count { Button("下移") { change { $0[keyPath: list].swapAt(at, at + 1) } } }
    }

    // MARK: Changes

    private func change(_ change: (inout AiReplySettings) -> Void) {
        var changed = settings
        change(&changed)
        if changed != settings { app.updateSettings { $0.aiReply = changed } }
    }

    private func save(_ entry: SettingsEntry, in list: WritableKeyPath<AiReplySettings, [AiReplyPreset]>) {
        let preset = AiReplyPreset(id: entry.id, label: entry.name, prompt: entry.text)
        withAnimation(Motion.standard) {
            change { settings in
                if let at = settings[keyPath: list].firstIndex(where: { $0.id == entry.id }) {
                    settings[keyPath: list][at] = preset
                } else {
                    settings[keyPath: list].append(preset)
                }
            }
        }
    }

    private func delete(_ id: String, from list: WritableKeyPath<AiReplySettings, [AiReplyPreset]>) {
        guard let at = settings[keyPath: list].firstIndex(where: { $0.id == id }) else { return }
        let preset = settings[keyPath: list][at]
        withAnimation(Motion.standard) { change { $0[keyPath: list].remove(at: at) } }
        app.toasts.show("已删除“\(preset.label)”", icon: "trash") {
            withAnimation(Motion.standard) { change { $0[keyPath: list].insert(preset, at: min(at, $0[keyPath: list].count)) } }
        }
    }

    private func restore() {
        let before = app.settings.aiReply
        withAnimation(Motion.standard) { app.updateSettings { $0.aiReply = nil } }
        app.toasts.show("已恢复默认的快捷回复与语气", icon: "arrow.counterclockwise") {
            withAnimation(Motion.standard) { app.updateSettings { $0.aiReply = before } }
        }
    }
}
