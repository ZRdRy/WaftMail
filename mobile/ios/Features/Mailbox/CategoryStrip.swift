import SwiftUI

/// The kinds of mail in the inbox. Without the model that sorts mail there are none, and no strip.
struct CategoryStrip: View {
    let store: MailListStore
    /// There is something to choose from.
    @State private var isOpen: Bool

    init(store: MailListStore) {
        self.store = store
        _isOpen = State(initialValue: !Self.categories(of: store).isEmpty)
    }

    var body: some View {
        let shown = Self.categories(of: store)
        Unfolding(isOpen: isOpen, closed: 12) { strip(shown) }
            .onChange(of: shown.isEmpty) { _, isEmpty in withAnimation(Motion.standard) { isOpen = !isEmpty } }
    }

    private func strip(_ shown: [(category: MailCategory, count: Int)]) -> some View {
        ScrollViewReader { proxy in
            ScrollView(.horizontal) {
                HStack(spacing: 8) {
                    chip(nil, Text("全部"), count: 0).id("all")
                    ForEach(shown, id: \.category.id) { chip($0.category.id, Text(verbatim: $0.category.name), count: $0.count).id($0.category.id) }
                }
                .padding(.horizontal, 20)
                .padding(.top, 14)
                .padding(.bottom, 6)
            }
            .scrollIndicators(.hidden)
            .fadesAtBars()
            .onChange(of: store.category) {
                withAnimation(Motion.standard) { proxy.scrollTo(store.category ?? "all", anchor: .center) }
            }
        }
    }

    /// Those with mail, and the one that is on even when its last mail has just gone.
    private static func categories(of store: MailListStore) -> [(category: MailCategory, count: Int)] {
        let counts = store.app.triage
        return ([(MailCategory.reply, counts.reply)] + MailCategory.all.map { ($0, counts.categories[$0.id] ?? 0) })
            .filter { $0.1 > 0 || $0.0.id == store.category }
            .map { (category: $0.0, count: $0.1) }
    }

    private func chip(_ id: String?, _ name: Text, count: Int) -> some View {
        let isOn = store.category == id
        return Button {
            Haptic.tick()
            store.show(category: isOn ? nil : id)
        } label: {
            HStack(spacing: 6) {
                name.font(15, .medium)
                if count > 0 { Text(count, format: .number).font(13).monospacedDigit().foregroundStyle(isOn ? .white.opacity(0.8) : .ink3) }
            }
            .foregroundStyle(isOn ? .white : .ink)
            .padding(.horizontal, 14)
            .frame(height: 36)
            .background(isOn ? Color.brand : .card.opacity(0.74), in: .capsule)
            .overlay { if !isOn { Capsule().strokeBorder(Color.hairline, lineWidth: 0.5) } }
        }
        .buttonStyle(.pressable)
        .animation(.easeOut(duration: 0.2), value: isOn)
        .accessibilityAddTraits(isOn ? .isSelected : [])
    }
}
