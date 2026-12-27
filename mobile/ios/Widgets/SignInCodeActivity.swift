import ActivityKit
import SwiftUI
import WidgetKit

@main
struct WaftWidgets: WidgetBundle {
    var body: some Widget { SignInCodeActivity() }
}

/// The login code outside the app: on the lock screen, and in the Dynamic Island over other apps.
struct SignInCodeActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: SignInCodeAttributes.self) { context in
            CodeRow(context: context)
                .padding(.vertical, 16)
                .padding(.horizontal, 18)
                .activityBackgroundTint(.black.opacity(0.78))
                .activitySystemActionForegroundColor(.white)
                .widgetURL(SignInCodeAttributes.url)
        } dynamicIsland: { context in
            DynamicIsland {
                DynamicIslandExpandedRegion(.bottom) {
                    CodeRow(context: context).padding(.horizontal, 6)
                }
            } compactLeading: {
                KeySymbol().padding(.leading, 2)
            } compactTrailing: {
                Text(verbatim: context.attributes.readable)
                    .font(.system(size: 15, weight: .semibold, design: .rounded))
                    .monospacedDigit()
                    .lineLimit(1)
                    .minimumScaleFactor(0.6)
                    .foregroundStyle(.white.opacity(context.isStale ? 0.5 : 1))
                    .accessibilityLabel(spoken(context.attributes.readable))
            } minimal: {
                KeySymbol()
            }
            .keylineTint(.accountBlue)
            .widgetURL(SignInCodeAttributes.url)
        }
    }
}

/// Who sent it, the code, and the button that copies it.
private struct CodeRow: View {
    var context: ActivityViewContext<SignInCodeAttributes>

    /// As text only: a sender's name may contain what Markdown takes for a format or a link.
    private var title: String {
        let sender = context.attributes.sender
        return context.isStale ? String(localized: "\(sender) · 可能已过期") : String(localized: "\(sender) · 登录验证码")
    }

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: "key.fill")
                .font(.system(size: 17, weight: .semibold))
                .foregroundStyle(.white)
                .frame(width: 42, height: 42)
                .background(Color.accountBlue, in: .circle)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 0) {
                Text(verbatim: title)
                    .font(.system(size: 13))
                    .foregroundStyle(.white.opacity(0.62))
                Text(verbatim: context.attributes.readable)
                    .font(.system(size: 25, weight: .semibold, design: .rounded))
                    .monospacedDigit()
                    .tracking(1.4)
                    .foregroundStyle(.white.opacity(context.isStale ? 0.6 : 1))
                    .accessibilityLabel(spoken(context.attributes.readable))
            }
            .lineLimit(1)
            .minimumScaleFactor(0.6)
            .frame(maxWidth: .infinity, alignment: .leading)
            Button(intent: CopySignInCode()) {
                HStack(spacing: 6) {
                    Image(systemName: context.state.isCopied ? "checkmark" : "doc.on.doc")
                    Text(context.state.isCopied ? "已复制" : "复制")
                }
                .font(.system(size: 15.5, weight: .semibold))
                .foregroundStyle(.white)
                .padding(.horizontal, 16)
                .frame(height: 42)
                .background(context.state.isCopied ? Color.doneGreen : .accountBlue, in: .capsule)
            }
            .buttonStyle(.plain)
            .contentTransition(.symbolEffect)
        }
    }
}

private struct KeySymbol: View {
    var body: some View {
        Image(systemName: "key.fill")
            .font(.system(size: 14, weight: .semibold))
            .foregroundStyle(Color.keyBlue)
            .accessibilityLabel("登录验证码")
    }
}

/// VoiceOver reads a code sign by sign.
private func spoken(_ code: String) -> Text {
    Text(verbatim: code).speechSpellsOutCharacters()
}

private extension Color {
    static let accountBlue = Color(red: 0x2f / 255, green: 0x74 / 255, blue: 0xf0 / 255)
    /// The same on black at a small size.
    static let keyBlue = Color(red: 0x7c / 255, green: 0xb3 / 255, blue: 0xff / 255)
    static let doneGreen = Color(red: 0x1f / 255, green: 0xa0 / 255, blue: 0x5a / 255)
}
