import SwiftUI

/// The keys that work with a hardware keyboard.
struct ShortcutsPage: View {
    var body: some View {
        SettingsFrame("快捷键") {
            CellGroup { rows(Shortcut.letters) }
            CellGroup(footer: Text("接上键盘后可以用。")) { rows(Shortcut.combinations) }
        }
    }

    private func rows(_ shortcuts: [(name: LocalizedStringResource, keys: String)]) -> some View {
        ForEach(shortcuts, id: \.keys) { shortcut in
            Cell(Text(shortcut.name)) {
                Text(verbatim: shortcut.keys).font(15, .medium, design: .monospaced).foregroundStyle(.ink3)
            }
            .accessibilityElement(children: .combine)
        }
    }
}
