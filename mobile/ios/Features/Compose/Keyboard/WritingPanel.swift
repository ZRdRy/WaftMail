import SwiftUI

/// What the AI can do with the text, or what it needs before it can do anything.
struct WritingPanel: View {
    var model: ComposeModel
    @Environment(AppModel.self) private var app
    @Environment(\.panelSpread) private var spread

    var body: some View {
        if app.aiEnabled { choices } else { setup }
    }

    private var choices: some View {
        let isWide = spread.isWide, half: [PanelRow] = [.share(1), .share(1), .share(1)]
        return PanelGrid(columns: isWide ? 4 : 3, rows: isWide ? half : [.fixed(48)] + half) {
            Button { act(model.ask) } label: {
                HStack(spacing: 10) {
                    Image(systemName: "sparkles").font(.system(size: 18, weight: .medium)).foregroundStyle(.brand).accessibilityHidden(true)
                    Text("告诉 AI 要写什么").font(16.5).foregroundStyle(.ink3)
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 16)
            }
            .buttonStyle(PanelCellStyle(cornerRadius: 24))
            .columns(isWide ? 2 : 3)
            ForEach(Polish.allCases) { polish in
                PanelCell(name: polish.name, sign: polish.sign, tint: .brand) { act { change(polish) } }
                    .columns(isWide && polish == Polish.allCases.last ? 2 : 1)
            }
        }
    }

    private func change(_ polish: Polish) {
        guard !model.editor.isBlank else { return model.ask() }
        model.keyboard.closePanel { [model] in
            model.keyboard.hide()
            model.app.router.present(.polish(polish, draftId: model.id))
        }
    }

    private var setup: some View {
        VStack(spacing: 16) {
            Image(systemName: "sparkles").font(.system(size: 26)).foregroundStyle(.brand).accessibilityHidden(true)
            Text("先选一个 AI 服务，填好密钥就能用。也可以连自己电脑上的模型。").font(15).foregroundStyle(.ink2).balanced()
            Button("去设置") { act(model.drafting.openSettings) }.buttonStyle(.wide()).fixedSize()
        }
        .padding(.horizontal, 24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func act(_ action: () -> Void) {
        Haptic.tick()
        action()
    }
}
