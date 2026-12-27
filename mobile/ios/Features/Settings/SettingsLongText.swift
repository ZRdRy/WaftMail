import SwiftUI

/// A text of several lines kept with the settings: saved a moment after the last key, and when
/// the page is left.
struct SettingsLongText: View {
    var title: Text
    @Binding var saved: String
    var prompt: Text
    var limit: Int
    @State private var text: String
    @FocusState private var isFocused: Bool

    init(_ title: Text, saved: Binding<String>, prompt: Text, limit: Int) {
        self.title = title
        _saved = saved
        self.prompt = prompt
        self.limit = limit
        _text = State(initialValue: saved.wrappedValue)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SettingsTextRow(title, text: $text, prompt: prompt).focused($isFocused)
            if text.utf16.count > limit {
                Text("最多 \(limit) 个字，后面的不会保存").font(13).foregroundStyle(.danger).padding(.horizontal, 16).padding(.bottom, 12)
            }
        }
        .task(id: text) {
            try? await Task.sleep(for: .milliseconds(400))
            if !Task.isCancelled { save() }
        }
        .onChange(of: isFocused) { if !isFocused { save() } }
        // Changed by something else on the page, such as 恢复默认.
        .onChange(of: saved) { if saved != kept { text = saved } }
        .onDisappear(perform: save)
    }

    /// What of the text is kept. The service only gets this much of it.
    private var kept: String {
        text.utf16.count > limit ? String(decoding: text.utf16.prefix(limit), as: UTF16.self) : text
    }

    private func save() { if kept != saved { saved = kept } }
}
