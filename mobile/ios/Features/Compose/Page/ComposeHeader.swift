import SwiftUI

/// Closing and sending, always in reach, and what else can be done with the message: above it, or
/// at the side where the system has its bar there.
struct ComposeHead: ViewModifier {
    var model: ComposeModel

    @ViewBuilder func body(content: Content) -> some View {
        if #available(iOS 27.1, *) { AnyEdge(model: model, page: content) } else { content.modifier(Above(model: model)) }
    }

    private struct Above: ViewModifier {
        var model: ComposeModel

        func body(content: Content) -> some View {
            content
                .safeAreaBar(edge: .top, spacing: 0) { ComposeHeader(model: model) }
                // As a page beside the mail it would have the system's too, with nothing in it.
                .toolbarVisibility(.hidden, for: .navigationBar)
        }
    }

    @available(iOS 27.1, *)
    private struct AnyEdge<Page: View>: View {
        var model: ComposeModel
        var page: Page
        @Environment(\.toolbarVerticalEdge) private var edge
        @Environment(AppModel.self) private var app

        var body: some View {
            if edge == nil {
                page.modifier(Above(model: model))
            } else {
                NavigationStack {
                    page
                        .safeAreaBar(edge: .top, spacing: 0) { ComposeNote(model: model).padding(EdgeInsets(top: 14, leading: 20, bottom: 2, trailing: 20)) }
                        .toolbarTitleDisplayMode(.inline)
                        .toolbar {
                            ToolbarItem(placement: .cancellationAction) { Button("关闭", systemImage: "xmark") { model.close(.drafts) }.tint(.ink) }
                            if model.phase == .ready {
                                ToolbarItem(placement: .confirmationAction) { SendTool(model: model) }.staysInView()
                                ToolbarOverflowMenu { ComposeChoices(model: model) }
                            }
                        }
                }
            }
        }
    }
}

extension ComposeModel {
    /// Closes the page; `ending` says what becomes of the message.
    func close(_ ending: Ending) {
        self.ending = ending
        app.router.dismiss()
    }
}

private struct ComposeHeader: View {
    var model: ComposeModel

    var body: some View {
        HStack(spacing: 8) {
            GlassIconButton("关闭", icon: "xmark") { model.close(.drafts) }
            ComposeNote(model: model).padding(.leading, 4)
            if model.phase == .ready {
                Menu { ComposeChoices(model: model) } label: { GlassIcon("ellipsis") }
                    .menuOrder(.fixed)
                    .tint(.ink)
                    .accessibilityLabel("更多")
                SendButton(model: model)
            }
        }
        .padding(EdgeInsets(top: 14, leading: 16, bottom: 8, trailing: 16))
    }
}

/// What is being written, and whether it is safe.
private struct ComposeNote: View {
    var model: ComposeModel

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(model.title).font(17, .bold).accessibilityAddTraits(.isHeader)
            note
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder private var note: some View {
        if model.saveProblem != nil {
            Text("还没存下来，正在重试").font(12).foregroundStyle(.amber)
        } else if model.isSaved {
            Text("草稿已保存").font(12).foregroundStyle(.ink3).transition(.opacity)
        }
    }

}

private struct ComposeChoices: View {
    var model: ComposeModel

    var body: some View {
        Section {
            Button("收到底部，先看别的邮件", systemImage: "rectangle.bottomthird.inset.filled") { model.close(.waiting) }
            Button("存为草稿并关闭", systemImage: "doc.text") { model.close(.drafts) }
            Button("把正文存为模板", systemImage: "square.and.arrow.down", action: model.saveAsTemplate).disabled(model.editor.isBlank)
        }
        Button("舍弃", systemImage: "trash", role: .destructive) { model.close(.discarded) }
    }
}

/// Sending from the system's own bar.
private struct SendTool: View {
    var model: ComposeModel

    var body: some View {
        Button("发送", systemImage: "arrow.up") { Task { await model.send() } }
            .buttonStyle(.glassProminent)
            .tint(.brand)
            .disabled(model[.to].isEmpty)
            .keyboardShortcut(.return, modifiers: .command)
    }
}

private struct SendButton: View {
    var model: ComposeModel
    /// Sending usually takes no time to speak of. Only when it does, the button says so.
    @State private var isSlow = false

    var body: some View {
        let isReady = !model[.to].isEmpty
        Button { Task { await model.send() } } label: {
            ZStack {
                GlassIcon("arrow.up", isProminent: true).opacity(isSlow ? 0 : 1)
                if isSlow { ProgressView().tint(.brand) }
            }
        }
        .buttonStyle(.plain)
        .opacity(isReady ? 1 : 0.38)
        .animation(.easeOut(duration: 0.2), value: isReady)
        .keyboardShortcut(.return, modifiers: .command)
        .accessibilityLabel("发送")
        .task(id: model.isSending) {
            isSlow = false
            guard model.isSending else { return }
            try? await Task.sleep(for: .milliseconds(300))
            if !Task.isCancelled { isSlow = true }
        }
    }
}
