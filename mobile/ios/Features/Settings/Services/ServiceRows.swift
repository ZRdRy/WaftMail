import SwiftUI

/// The key of a service: a field for a new one, a button that removes the one kept, and the page
/// where the service hands them out.
struct ServiceKeyRows: View {
    @Bindable var setup: ServiceSetup
    var prompt: Text = Text("粘贴后自动测试")
    /// Who hands out keys, and where.
    var source: (name: String, page: String)?
    @Environment(\.openURL) private var openURL

    var body: some View {
        let keepsKey = setup.hasKey && setup.needsKey
        SettingsFieldRow(
            Text("密钥"), text: $setup.key, prompt: setup.isSwitching ? Text(verbatim: "") : prompt, kind: .secret(isKept: keepsKey)
        )
        .overlay(alignment: .trailing) {
            if keepsKey, setup.key.isEmpty {
                Button(action: setup.askToRemoveKey) {
                    Image(systemName: "xmark.circle.fill").font(.system(size: 17)).foregroundStyle(.ink4).frame(width: 49, height: 44)
                }
                .buttonStyle(.pressable)
                .accessibilityLabel("清除密钥")
            }
        }
        .onChange(of: setup.key) { before, now in
            // Pasted, not typed: nothing more is coming.
            if now.count >= before.count + 8 { setup.commit() }
        }
        if let source, !setup.hasKey, !setup.isSwitching, let url = URL(string: source.page) {
            SettingsActionRow(keyPage(source.name)) { openURL(url) } trailing: {
                Image(systemName: "arrow.up.right").font(.system(size: 14, weight: .medium)).foregroundStyle(.brandText)
            }
        }
    }

    /// A Chinese name sits in the sentence without spaces around it.
    private func keyPage(_ name: String) -> Text {
        name.unicodeScalars.contains { ("\u{4e00}"..."\u{9fff}").contains($0) } ? Text("前往\(name)获取密钥") : Text("前往 \(name) 获取密钥")
    }
}

/// The row that tries a service, what came of it, and what to do if it failed.
struct ServiceCheckRows: View {
    var title: Text
    var setup: ServiceSetup

    init(_ title: Text, setup: ServiceSetup) {
        self.title = title
        self.setup = setup
    }

    var body: some View {
        SettingsActionRow(title, action: setup.tryService) { result }
            .disabled(setup.gap != nil || setup.check == .trying)
            .sensoryFeedback(trigger: setup.check) { _, now in
                switch now {
                case .works: .success
                case .fails: .error
                default: nil
                }
            }
        if case .works(_, let sample?) = setup.check, !sample.isEmpty {
            Cell(Text("试译结果"), detail: Text(verbatim: sample)) { EmptyView() }.accessibilityElement(children: .combine)
        }
        if case .fails(let message, let detail) = setup.check {
            HStack(alignment: .firstTextBaseline, spacing: 9) {
                Image(systemName: "exclamationmark.circle").font(.system(size: 15, weight: .medium)).foregroundStyle(.danger)
                VStack(alignment: .leading, spacing: 4) {
                    Text(verbatim: message).font(15)
                    if !detail.isEmpty, detail != message {
                        Text(verbatim: detail).font(13).foregroundStyle(.ink3).lineLimit(6).textSelection(.enabled)
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .accessibilityElement(children: .combine)
            if !setup.typedKey.isEmpty { SettingsActionRow(Text("仍然保存密钥"), action: setup.keepAnyway) }
        }
    }

    @ViewBuilder private var result: some View {
        switch setup.check {
        case .trying:
            ProgressView()
        case .works(let milliseconds, _):
            HStack(spacing: 6) {
                Image(systemName: "checkmark").font(.system(size: 14, weight: .semibold)).foregroundStyle(.positive)
                Text("\(milliseconds) 毫秒").font(16).foregroundStyle(.ink3).monospacedDigit()
            }
            .accessibilityElement(children: .combine)
            .accessibilityLabel("连接正常，\(milliseconds) 毫秒")
        case .fails, nil:
            if let gap = setup.gap { Text(gap).font(16).foregroundStyle(.ink3) }
        }
    }
}
