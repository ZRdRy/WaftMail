import SwiftUI

/// Search: a page that takes the place of the list at once, with its field above the keyboard.
/// It finds mail, people and attachments, and also the app's own pages, settings and actions.
struct SearchPage: View {
    @Environment(AppModel.self) private var app
    @State private var model: SearchModel
    @State private var isEditing: Bool
    @State private var retries = 0
    private let route: Route

    /// With words to start from, the results come first and the keyboard stays away.
    init(query: String) {
        let route = Route.search(query: query), model = AppModel.shared.router.memory(of: route) { SearchModel(text: query) }
        self.route = route
        _model = State(initialValue: model)
        _isEditing = State(initialValue: model.question.isEmpty)
    }

    var body: some View {
        ScrollViewReader { reader in
            List {
                Group {
                    if model.question.isEmpty || (model.answer == nil && model.failure == nil) {
                        SearchStart(model: model)
                    } else if let answer = model.answer {
                        SearchResults(model: model, answer: answer, onRun: run, onOpen: open, onOpenFile: open)
                    } else if let failure = model.failure {
                        FailedLoad(title: "这次没有搜成", reason: failure) { retries += 1 }
                    }
                }
                .listRowInsets(EdgeInsets())
                .listRowSeparator(.hidden)
                .listRowBackground(Color.clear)
            }
            .listStyle(.plain)
            .contentMargins(.bottom, 14, for: .scrollContent)
            .environment(\.defaultMinListRowHeight, 0)
            .scrollContentBackground(.hidden)
            .scrollDismissesKeyboard(.immediately)
            .remembers(model.place)
            .onChange(of: model.answer?.question) { reader.scrollTo(SearchResults.top, anchor: .top) }
        }
        .safeAreaBar(edge: .top) { SearchScope(scope: $model.scope) }
        .safeAreaBar(edge: .bottom) { fieldBar }
        .background { Color.paper.ignoresSafeArea() }
        // The bar is not shown; the pages opened from here name the way back.
        .navigationTitle("搜索")
        .toolbarVisibility(.hidden, for: .navigationBar)
        .modifier(QuickFade())
        .background { SwipeBack() }
        .accessibilityAction(.escape, close)
        .onAppear(perform: start)
        .task { await model.loadFrequent(in: app) }
        .task(id: Trigger(question: model.question, revision: app.mailRevision, retries: retries)) { await model.look(in: app) }
    }

    /// Everything that asks for a fresh answer.
    private struct Trigger: Hashable {
        var question: SearchQuestion
        var revision: Int
        var retries: Int
    }

    private var fieldBar: some View {
        FieldBar(isRaised: isEditing) {
            Image(systemName: "magnifyingglass").font(.system(size: 18, weight: .medium)).accessibilityHidden(true)
            tokens
            SearchField(
                text: $model.text, isEditing: $isEditing,
                prompt: model.filters.isEmpty ? String(localized: "搜索邮件、联系人、附件") : "",
                onDeleteInEmpty: { _ = model.filters.popLast() },
                onSubmit: {
                    model.remember(in: app.prefs)
                    UIApplication.shared.endEditing()
                }
            )
            if !model.text.isEmpty || !model.filters.isEmpty {
                Button {
                    model.clear()
                    isEditing = true
                } label: {
                    Image(systemName: "xmark.circle.fill").font(.system(size: 18)).foregroundStyle(.ink4)
                        .frame(width: 30, height: 44).contentShape(.rect.inset(by: -6))
                }
                .buttonStyle(.plain)
                .padding(.trailing, -6)
                .accessibilityLabel("清空")
            }
        } trailing: {
            GlassIconButton("关闭搜索", icon: "xmark", size: 48, action: close).keyboardShortcut(.cancelAction)
        }
    }

    /// The filters that are on; tapping one takes it away.
    private var tokens: some View {
        ForEach(model.filters) { filter in
            Button { model.filters.removeAll { $0 == filter } } label: {
                Text(filter.name)
                    .font(14, .medium)
                    .foregroundStyle(.white)
                    .padding(.horizontal, 11)
                    .frame(minHeight: 28)
                    .background(.brand, in: .capsule)
                    .contentShape(.rect.inset(by: -8))
            }
            .buttonStyle(.pressable)
            .fixedSize()
            .accessibilityHint("移除这个筛选")
        }
    }

    /// Begins in the mailbox of the page the search was opened from.
    private func start() {
        guard !model.hasStarted else { return }
        model.hasStarted = true
        model.scope = app.scope
        if case .list(let list)? = app.router.list(below: route), let folder = app.folder(list.folderId) { model.scope = folder.accountId }
    }

    private func close() {
        UIApplication.shared.endEditing()
        app.router.close(route)
    }

    private func run(_ command: SearchCommand) {
        UIApplication.shared.endEditing()
        command.run(in: app, from: route)
    }

    /// Opens the mail a file came with.
    private func open(_ file: FoundAttachment) {
        UIApplication.shared.endEditing()
        model.remember(in: app.prefs)
        app.router.push(.thread(ThreadRef(id: file.threadId, spam: file.isSpam, messageId: file.messageId)), from: route)
    }

    private func open(_ hit: MailHit) {
        UIApplication.shared.endEditing()
        model.remember(in: app.prefs)
        if hit.isDraft, let draft = hit.messageId {
            app.router.compose(.draft(messageId: draft))
        } else {
            let order = model.answer?.mail.filter { !$0.isDraft }.map(\.threadId) ?? []
            app.router.push(.thread(ThreadRef(id: hit.threadId, spam: hit.isSpam, messageId: hit.messageId, order: order)), from: route)
        }
    }
}

/// The mailbox to look in, above the results.
private struct SearchScope: View {
    @Environment(AppModel.self) private var app
    @Binding var scope: String?

    var body: some View {
        if app.accounts.count > 1 {
            // Side by side as long as the names fit.
            ViewThatFits(in: .horizontal) {
                if app.accounts.count <= 3 { picker.pickerStyle(.segmented) }
                menu
            }
            .padding(.horizontal, 20)
            .padding(.top, 8)
            .padding(.bottom, 6)
        }
    }

    private var picker: some View {
        Picker("在哪个邮箱里搜索", selection: Binding { scope } set: { scope = $0; Haptic.tick() }) {
            Text("全部邮箱").tag(String?.none)
            ForEach(app.accounts) { Text(verbatim: app.name(of: $0)).tag(String?.some($0.id)) }
        }
    }

    private var menu: some View {
        Menu { picker.pickerStyle(.inline) } label: {
            HStack(spacing: 6) {
                if let account = app.account(scope) { Text(verbatim: app.name(of: account)) } else { Text("全部邮箱") }
                Image(systemName: "chevron.up.chevron.down").font(.system(size: 12, weight: .medium)).foregroundStyle(.ink3)
            }
            .font(15, .semibold)
            .lineLimit(1)
            .padding(.horizontal, 16)
            .frame(minHeight: 38)
            .glassEffect(.regular.interactive(), in: .capsule)
        }
        .buttonStyle(.plain)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// The list turns into the search and back, rather than sliding aside.
private struct QuickFade: ViewModifier {
    func body(content: Content) -> some View {
        if #available(iOS 27, *) { content.navigationTransition(.crossFade) } else { content }
    }
}
