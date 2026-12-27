import SwiftUI

/// The things to do that were found in the mail or written down by hand.
struct TodosPage: View {
    enum Focus: Hashable { case new, item(String) }

    @Environment(AppModel.self) private var app
    @Environment(\.barEdge) private var barEdge
    @State private var model = AppModel.shared.router.memory(of: .todos) { TodosModel() }
    @State private var editing: String?
    @State private var scrolled: CGFloat = 0
    @FocusState private var focus: Focus?

    var body: some View {
        ScrollViewReader { reader in
            List {
                Section { heading }
                    .listRowInsets(EdgeInsets())
                    .listRowSeparator(.hidden)
                    .listRowBackground(Color.clear)
                Section { rows(scrollingWith: reader) }
                    .listRowInsets(EdgeInsets())
                    .listRowSeparator(.hidden)
            }
            .listStyle(.insetGrouped)
            .listSectionSpacing(.custom(0))
            .listSectionMargins(.horizontal, 16)
            .contentMargins(.top, 0, for: .scrollContent)
            .environment(\.defaultMinListRowHeight, 0)
            .scrollContentBackground(.hidden)
            .scrollDismissesKeyboard(.interactively)
            .onScrollGeometryChange(for: CGFloat.self) { $0.contentOffset.y + $0.contentInsets.top } action: { scrolled = $1 }
            .remembers(model.place)
            .safeAreaBar(edge: .bottom) { bar(scrollingWith: reader) }
        }
        .background { ZStack { Color.group.ignoresSafeArea(); Sky(height: 276, scrolled: 92 + scrolled) } }
        .toolbar {
            if barEdge == nil { ToolbarItem(placement: .principal) { BarTitle(Text("待办"), isShown: scrolled > 32) } }
            MoreMenu(edge: barEdge) { choices }
        }
        .navigationTitle(barEdge == nil ? "待办" : "")
        .toolbarTitleDisplayMode(.inline)
        // Leaving the words of a to-do keeps them, unless another one is being edited by now.
        .onChange(of: focus) { old, _ in if let editing, old == .item(editing) { self.editing = nil } }
        .task(id: app.todosRevision) { await model.refresh(in: app) }
    }

    // MARK: Above the list

    private var heading: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("待办").font(34, .bold).accessibilityAddTraits(.isHeader)
            Text("\(model.openCount) 项待处理")
                .font(14.5)
                .foregroundStyle(.ink2)
                .contentTransition(.numericText())
                .opacity(model.items == nil ? 0 : 1)
                .padding(.top, 4)
            Picker("显示", selection: $model.showsDone.animation(Motion.quick)) {
                Text("待处理").tag(false)
                Text("已完成").tag(true)
            }
            .pickerStyle(.segmented)
            .padding(.horizontal, -4)
            .padding(.top, 17)
        }
        .padding(.horizontal, 4)
        .padding(.top, 3)
        .padding(.bottom, 25)
        .background { ScrollFinder(model.place) }
    }

    @ViewBuilder private var choices: some View {
        if app.aiEnabled {
            Button("从最近的邮件里提取", systemImage: "sparkles") { model.scan(in: app) }.disabled(model.isScanning)
        }
        Button("清除已完成", systemImage: "text.badge.xmark") {
            model.remove(model.rows(done: true), note: "已清除", in: app)
        }
        .disabled(model.rows(done: true).isEmpty)
        Divider()
        Button("自动提取设置", systemImage: "slider.horizontal.3", action: openSettings)
    }

    // MARK: The list

    @ViewBuilder private func rows(scrollingWith reader: ScrollViewProxy) -> some View {
        let rows = model.rows(done: model.showsDone)
        if rows.isEmpty {
            Group {
                if model.items != nil {
                    empty
                } else if let failure = model.failure {
                    FailedLoad(title: "待办没有读出来", reason: failure) { Task { await model.refresh(in: app) } }
                }
            }
            .listRowBackground(Color.clear)
        } else {
            ForEach(rows) { item in
                TodoRow(
                    item: item, isTicked: model.isTicked(item), sender: item.threadId.flatMap { model.senders[$0] },
                    isEditing: editing == item.id, focus: $focus,
                    onToggle: { model.toggle(item, in: app) },
                    onEdit: { editing = item.id },
                    onRename: { model.rename(item, to: $0, in: app) }
                )
                .overlay(alignment: .top) {
                    if item.id != rows.first?.id { Color.hairline.frame(height: 0.5).padding(.leading, 53).padding(.trailing, 16) }
                }
                .swipeActions {
                    Button("移除", systemImage: "trash", role: .destructive) { model.remove([item], note: "已移除待办", in: app) }
                        .labelStyle(.iconOnly)
                        .tint(SwipeAction.trash.tint)
                }
                .listRowBackground(Color.card)
            }
        }
    }

    @ViewBuilder private var empty: some View {
        if model.showsDone {
            BlankState(Text("还没有已完成的待办"))
        } else {
            VStack(spacing: 0) {
                if app.aiEnabled && app.settings.autoExtractTodos {
                    BlankState(Text("没有要做的事"), detail: Text("新邮件里的待办会自动出现在这里"))
                } else {
                    BlankState(Text("没有要做的事"), detail: Text("打开自动提取后，新邮件里的待办会自动出现在这里"))
                    Button("自动提取设置", action: openSettings).buttonStyle(.wide(.plain)).padding(.top, -48)
                }
            }
        }
    }

    private func openSettings() {
        UIApplication.shared.endEditing()
        app.router.push(.settings(.todos), from: .todos)
    }

    // MARK: Adding

    private func bar(scrollingWith reader: ScrollViewProxy) -> some View {
        FieldBar(isRaised: focus != nil) {
            Image(systemName: "plus").font(.system(size: 18, weight: .medium)).foregroundStyle(.brand).accessibilityHidden(true)
            TextField("添加待办", text: $model.newTitle, prompt: Text("添加待办").foregroundStyle(.ink3))
                .font(17)
                .submitLabel(.done)
                .focused($focus, equals: .new)
                .accessibilityLabel("添加待办")
                .onSubmit { add(scrollingWith: reader) }
                .onChange(of: model.newTitle) { if model.newTitle.count > 160 { model.newTitle = String(model.newTitle.prefix(160)) } }
        } trailing: {
            if app.aiEnabled {
                GlassIconButton("从最近的邮件里提取", icon: "sparkles", size: 48, isOn: model.isScanning) { model.scan(in: app) }
                    .symbolEffect(.pulse, isActive: model.isScanning)
            }
        }
    }

    /// Adds what was typed and stays ready for the next one.
    private func add(scrollingWith reader: ScrollViewProxy) {
        let title = model.newTitle.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !title.isEmpty else { return }
        focus = .new
        model.newTitle = ""
        Haptic.tap()
        withAnimation(Motion.quick) { model.showsDone = false }
        app.attempt {
            do {
                let id = try await model.add(title, in: app)
                withAnimation(Motion.standard) { reader.scrollTo(id) }
            } catch {
                if model.newTitle.isEmpty { model.newTitle = title }
                throw error
            }
        }
    }
}
