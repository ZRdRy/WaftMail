import SwiftUI

/// Choosing several people at once, those written to most first.
struct ContactPicker: View {
    var model: ComposeModel
    @State private var query = ""
    @State private var people: [Recipient] = []
    @State private var isLoaded = false
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(Text("选择联系人")) {
                GlassIconButton("完成", icon: "checkmark", isProminent: true) { dismiss() }
            }
            search
            list
        }
        .sheetStyle()
        .presentationDetents([.height(600), .large])
        .task(id: query) { await find() }
    }

    private var search: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass").font(.system(size: 16)).foregroundStyle(.ink3).accessibilityHidden(true)
            TextField("搜索姓名或地址", text: $query).font(16.5).textInputAutocapitalization(.never).autocorrectionDisabled().submitLabel(.done)
            if !query.isEmpty {
                Button("清除", systemImage: "xmark.circle.fill") { query = "" }
                    .labelStyle(.iconOnly).foregroundStyle(.ink4).buttonStyle(.plain).contentShape(.rect.inset(by: -12))
            }
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 44)
        .background(.sheetCard, in: .capsule)
        .padding(.horizontal, 16)
        .padding(.bottom, 12)
    }

    @ViewBuilder private var list: some View {
        if people.isEmpty, isLoaded {
            BlankState(Text(query.isEmpty ? "还没有联系人" : "没有找到"), detail: query.isEmpty ? Text("往来过的人会自动出现在这里") : nil, isSmall: true)
        } else {
            ScrollView {
                CellGroup { ForEach(people) { row($0) } }.padding(.bottom, 24)
            }
            .scrollDismissesKeyboard(.immediately)
        }
    }

    private func row(_ person: Recipient) -> some View {
        let isChosen = model[.to].contains { $0.id == person.id }
        return Button {
            Haptic.tick()
            if isChosen { model.remove(person, from: .to) } else { model.add([person], to: .to) }
        } label: {
            HStack(spacing: 12) {
                Avatar(name: person.name, email: person.email, size: 32)
                PersonName(person: person)
                Spacer(minLength: 0)
                ZStack {
                    Circle().strokeBorder(.ink4, lineWidth: 1.6).opacity(isChosen ? 0 : 1)
                    Circle().fill(.brand).opacity(isChosen ? 1 : 0)
                    Image(systemName: "checkmark").font(.system(size: 12, weight: .bold)).foregroundStyle(.white).opacity(isChosen ? 1 : 0)
                }
                .frame(width: 25, height: 25)
                .accessibilityHidden(true)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 9)
            .contentShape(.rect)
        }
        .buttonStyle(.cell)
        .accessibilityAddTraits(isChosen ? .isSelected : [])
    }

    private func find() async {
        if isLoaded { try? await Task.sleep(for: .milliseconds(80)) }
        guard !Task.isCancelled, let found = try? await model.core.contacts(matching: HTMLText.trimmed(query)), !Task.isCancelled else { return }
        people = found.map { Recipient(email: $0.email, name: $0.name) }
        isLoaded = true
    }
}
