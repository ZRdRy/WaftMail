import SwiftUI

/// The row above the keyboard: the tools, or what to tell the AI, or the versions it wrote.
struct ComposeBar: View {
    var model: ComposeModel

    var body: some View {
        ZStack {
            if model.drafting.isShown {
                VersionBar(drafting: model.drafting).transition(.opacity)
            } else if model.isAsking {
                AskBar(model: model).transition(.opacity)
            } else {
                ToolRow(model: model).transition(.opacity)
            }
        }
        .frame(maxWidth: .infinity, minHeight: 48, maxHeight: 48)
        .glassEffect(.regular.tint(Self.glass), in: .capsule)
        .padding(.horizontal, 12)
        .padding(.bottom, 8)
        .animation(Motion.quick, value: model.drafting.isShown)
    }

    /// Blue says which panel is open, so the colours of what passes below must not shine through.
    private static let glass = Color(light: .white.opacity(0.8), dark: Color(hex: 0x2c2f38, opacity: 0.8))
}

/// Four tools, each with a panel in the keyboard's place, and the way back to the keyboard.
private struct ToolRow: View {
    var model: ComposeModel

    private var keyboard: Keyboard { model.keyboard }

    var body: some View {
        HStack(spacing: 0) {
            tool(.format, "格式", "textformat.size")
            tool(.attachments, "附件", "paperclip")
            tool(.ai, "AI 写作", "sparkles")
            tool(.insert, "插入", "plus")
            Spacer(minLength: 0)
            back
        }
        .padding(.horizontal, 6)
    }

    private func tool(_ panel: Keyboard.Panel, _ name: LocalizedStringKey, _ icon: String) -> some View {
        let isOpen = keyboard.panel == panel
        return Button { open(panel) } label: {
            Image(systemName: icon).font(.system(size: 19, weight: .medium)).foregroundStyle(isOpen ? .brand : .ink).frame(width: 43, height: 44)
                .environment(\.locale, .plainSymbols)
                // Otherwise the button is read out in the language of its symbol.
                .accessibilityHidden(true)
        }
        .buttonStyle(ToolButtonStyle())
        .popover(isPresented: floats(panel)) { FloatingPanel(model: model, panel: panel) }
        .accessibilityLabel(name)
        .accessibilityAddTraits(isOpen ? .isSelected : [])
    }

    private func floats(_ panel: Keyboard.Panel) -> Binding<Bool> {
        Binding { Keyboard.floats && keyboard.panel == panel } set: { if !$0, keyboard.panel == panel { keyboard.closePanel() } }
    }

    private func open(_ panel: Keyboard.Panel) {
        Haptic.tick()
        // There is nothing to change in an empty text: ask right away what to write.
        if panel == .ai, keyboard.panel != .ai, model.editor.isBlank, model.app.aiEnabled { return model.ask() }
        keyboard.toggle(panel)
    }

    private var back: some View {
        let isPanel = keyboard.panel != nil && !Keyboard.floats
        return Button {
            Haptic.tick()
            if isPanel { keyboard.showKeyboard() } else { keyboard.hide() }
        } label: {
            Image(systemName: isPanel ? "keyboard" : "chevron.down")
                .font(.system(size: 19, weight: .medium))
                .foregroundStyle(.ink)
                .contentTransition(.symbolEffect(.replace.offUp))
                .frame(width: 43, height: 44)
        }
        .buttonStyle(ToolButtonStyle())
        .accessibilityLabel(isPanel ? "回到键盘" : "收起键盘")
        .opacity(keyboard.isUp || isPanel ? 1 : 0)
        .disabled(!keyboard.isUp && !isPanel)
    }
}

extension Locale {
    /// For symbols that would otherwise show Chinese letters, which are hard to tell apart when small.
    static let plainSymbols = Locale(identifier: "en")
}

private struct ToolButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .contentShape(.rect)
            .scaleEffect(configuration.isPressed ? 1.14 : 1)
            .animation(Motion.quick, value: configuration.isPressed)
    }
}

/// Telling the AI what to write.
private struct AskBar: View {
    var model: ComposeModel

    var body: some View {
        let text = model.typed(in: .ask)
        let isEmpty = HTMLText.trimmed(text).isEmpty
        HStack(spacing: 10) {
            Image(systemName: "sparkles").font(.system(size: 18, weight: .medium)).foregroundStyle(.brand).accessibilityHidden(true)
            ComposeField(
                model: model, field: .ask, text: Binding { text } set: { model.setTyped($0, in: .ask) }, label: String(localized: "告诉 AI 要写什么"),
                prompt: String(localized: "告诉 AI 要写什么"), startsAtOnce: true, onReturn: go)
            if isEmpty {
                button("取消", "xmark", .ink) { model.keyboard.focusEditor() }
            } else {
                button("生成", "arrow.up", .white, action: go).background(.brand, in: .circle)
            }
        }
        .padding(.leading, 16)
        .padding(.trailing, 4)
    }

    private func button(_ name: LocalizedStringKey, _ icon: String, _ color: Color, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: icon).font(.system(size: 17, weight: .medium)).foregroundStyle(color).frame(width: 40, height: 40)
                .contentShape(.rect.inset(by: -4))
        }
        .buttonStyle(.pressable)
        .accessibilityLabel(name)
    }

    private func go() {
        let wish = HTMLText.trimmed(model.typed(in: .ask))
        guard !wish.isEmpty else { return }
        model.setTyped("", in: .ask)
        model.isAsking = false
        model.drafting.write(wish)
    }
}

/// While the AI writes, and afterwards: going through the versions, or having another one written.
private struct VersionBar: View {
    var drafting: Drafting

    var body: some View {
        Group {
            if drafting.isWriting { writing } else if let problem = drafting.problem { failed(problem) } else { versions }
        }
        .padding(.horizontal, 6)
    }

    private var writing: some View {
        HStack(spacing: 7) {
            Image(systemName: "sparkles").font(.system(size: 17, weight: .medium)).foregroundStyle(.brand).symbolEffect(.pulse).accessibilityHidden(true)
            Text("正在写…").font(15).foregroundStyle(.ink2)
            Spacer(minLength: 0)
            text("停止", icon: "stop.fill") { drafting.stop() }
        }
        .padding(.leading, 12)
    }

    private func failed(_ problem: AIProblem) -> some View {
        HStack(spacing: 7) {
            Text(verbatim: problem.text).font(14).foregroundStyle(.ink2).lineLimit(2).minimumScaleFactor(0.85)
            Spacer(minLength: 0)
            if problem.needsSettings { text("去设置") { drafting.openSettings() } } else { text("重试") { drafting.retry() } }
            icon("算了", "xmark") { drafting.accept() }
        }
        .padding(.leading, 12)
    }

    private var versions: some View {
        HStack(spacing: 0) {
            icon("上一版", "chevron.left") { drafting.show(version: drafting.current - 1) }.disabled(drafting.current == 0)
            Text(verbatim: "\(drafting.current + 1)/\(drafting.versions.count)").font(14).monospacedDigit().foregroundStyle(.ink2)
                .accessibilityLabel("第 \(drafting.current + 1) 版，共 \(drafting.versions.count) 版")
            icon("下一版", "chevron.right") { drafting.show(version: drafting.current + 1) }.disabled(drafting.current >= drafting.versions.count - 1)
            Spacer(minLength: 0)
            text("换一版") { drafting.redo(.different) }
            text("更短") { drafting.redo(.shorter) }
            text("更长") { drafting.redo(.longer) }
            Button { act(drafting.accept) } label: {
                Image(systemName: "checkmark").font(.system(size: 17, weight: .semibold)).foregroundStyle(.white)
                    .frame(width: 40, height: 40).background(.brand, in: .circle).contentShape(.rect.inset(by: -4))
            }
            .buttonStyle(.pressable)
            .padding(.leading, 4)
            .accessibilityLabel("就用这版")
        }
    }

    private func icon(_ name: LocalizedStringKey, _ icon: String, action: @escaping () -> Void) -> some View {
        Button { act(action) } label: {
            Image(systemName: icon).font(.system(size: 16, weight: .medium)).frame(width: 36, height: 44).contentShape(.rect)
        }
        .buttonStyle(VersionButtonStyle())
        .accessibilityLabel(name)
    }

    private func text(_ name: LocalizedStringKey, icon: String? = nil, action: @escaping () -> Void) -> some View {
        Button { act(action) } label: {
            HStack(spacing: 6) {
                if let icon { Image(systemName: icon).font(.system(size: 12)).accessibilityHidden(true) }
                Text(name).font(15, .medium).lineLimit(1)
            }
            .padding(.horizontal, 9)
            .frame(minHeight: 44)
            .contentShape(.rect)
        }
        .buttonStyle(VersionButtonStyle())
    }

    private func act(_ action: () -> Void) {
        Haptic.tick()
        action()
    }
}

private struct VersionButtonStyle: ButtonStyle {
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(isEnabled ? .ink : .ink4)
            .scaleEffect(configuration.isPressed ? 0.94 : 1)
            .animation(Motion.quick, value: configuration.isPressed)
    }
}
