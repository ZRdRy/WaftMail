import SwiftUI

/// Writing a message, on a sheet or beside the mail. Pulled down, the sheet puts the message aside
/// at the bottom of the lists.
struct ComposeSheet: View {
    var composition: Composition
    @Environment(AppModel.self) private var app
    @State private var model: ComposeModel?
    /// Two new messages, one over the other, look the same otherwise.
    @Environment(\.presentedId) private var id

    var body: some View {
        Group {
            if let model { ComposePage(model: model) } else { Color.clear }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .foregroundStyle(.ink)
        .background { Color.composePaper.ignoresSafeArea() }
        .presentationBackground(Color.composePaper)
        .presentationDragIndicator(.visible)
        .onAppear(perform: open)
        .onChange(of: isPresented) { close() }
        .onChange(of: app.router.above(id) == nil) { if $1, isPresented { model?.keyboard.comeBack() } }
        .onDisappear(perform: close)
    }

    private var isPresented: Bool { app.router.presented.contains { $0.id == id } }

    private func open() { if model == nil, let id { model = ComposeDesk.shared.model(for: composition, on: id) } }

    /// Something that covers the page, like the camera, also makes it disappear; so does a display
    /// that is folded, and the message goes on in another place.
    private func close() { if let model, !isPresented { ComposeDesk.shared.didClose(model) } }
}

nonisolated extension Color {
    /// The page a message is written on.
    static let composePaper = Color(0xffffff, 0x191a1f)
}

/// The page: the buttons at the top, what is written, and the tools above the keyboard.
struct ComposePage: View {
    static let space = "compose"

    @Bindable var model: ComposeModel
    @Environment(\.scenePhase) private var scenePhase
    /// Where the fields for people end, for the suggestions below them.
    @State private var bottoms: [ComposeModel.Field: CGFloat] = [:]
    @State private var hasStarted = false
    /// Folded as a laptop, the display has its fold between the tools and the keyboard.
    @State private var isLaptop = false

    var body: some View {
        ZStack(alignment: .top) {
            switch model.phase {
            case .opening: Color.clear
            case .ready: message
            case .failed(let reason): ComposeProblem(model: model, text: Text(plain: "\(reason)"), action: "重试")
            case .unsure:
                ComposeProblem(model: model, text: Text("上次投递结果未知。请先到“已发送”核对，没有的话再继续编辑，重新发送。"), action: "继续编辑")
            }
        }
        .modifier(ComposeHead(model: model))
        .safeAreaInset(edge: .bottom, spacing: 0) { if model.phase == .ready { tools } }
        .onGeometryChange(for: Bool.self) { $0.fold.map { $0.isBent && !$0.isUpright } ?? false } action: { isLaptop = $0 }
        .modifier(ComposeDrop(model: model))
        .modifier(ComposeCommands(model: model))
        .modifier(ComposeExtras(model: model))
        .onChange(of: scenePhase) { if scenePhase != .active { model.saveBeforeSleep() } }
        .task(id: model.phase) { await startTyping() }
    }

    private var tools: some View {
        ComposeBar(model: model).background {
            // The text ends behind the tools, and does not come out again on the fold.
            if isLaptop { Color.composePaper.padding(.top, 24).ignoresSafeArea(edges: .bottom) }
        }
    }

    private var message: some View {
        ScrollViewReader { page in
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    ComposeFields(model: model) { bottoms[$0] = $1 }
                    ComposeText(model: model)
                }
            }
            .scrollDismissesKeyboard(.never)
            .onChange(of: model.files.count) { old, new in
                // A new file may be below the edge of the page.
                if new > old { withAnimation(Motion.standard) { page.scrollTo(ComposeText.filesId, anchor: .bottom) } }
            }
            .onChange(of: model.editor.end) { if model.drafting.isWriting { model.editor.followEnd() } }
        }
        .overlay(alignment: .top) {
            if let field = model.lookup.field, !model.lookup.suggestions.isEmpty {
                RecipientSuggestions(lookup: model.lookup).padding(.top, bottoms[field] ?? 0).transition(.opacity)
            }
        }
        .coordinateSpace(.named(Self.space))
    }

    /// Typing starts once the page is up: where it was left, or where something is missing.
    private func startTyping() async {
        guard model.phase == .ready, !hasStarted, !model.drafting.isShown else { return }
        hasStarted = true
        try? await Task.sleep(for: .milliseconds(420))
        guard !Task.isCancelled, model.focus == nil, model.extra == nil else { return }
        if let field = model.lastFocus { return model.setFocus(field) }
        if model[.to].isEmpty { return model.setFocus(.to) }
        model.editor.focus(atEnd: model.kind == .draft)
    }
}

/// The message cannot be opened: what is wrong, and a way on.
private struct ComposeProblem: View {
    var model: ComposeModel
    var text: Text
    var action: LocalizedStringKey

    var body: some View {
        VStack(spacing: 18) {
            Image(systemName: "exclamationmark.circle").font(.system(size: 30)).foregroundStyle(.ink4).accessibilityHidden(true)
            text.font(16).foregroundStyle(.ink2).balanced()
            Button(action, action: model.openAgain).buttonStyle(.wide(.soft)).fixedSize()
        }
        .padding(.horizontal, 40)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
