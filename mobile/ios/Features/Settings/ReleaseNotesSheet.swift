import SwiftUI

/// What this version brings, in a few lines.
struct ReleaseNotesSheet: View {
    @Environment(\.dismiss) private var dismiss

    private static let news: [(icon: String, title: LocalizedStringResource, text: LocalizedStringResource)] = [
        ("wind", "Waft 来到 iPhone", "桌面版的收信、写信、AI 和安全检查都在这里。"),
        ("hand.raised", "左右滑就能处理", "归档、删除、稍后，都可以撤销。"),
        ("number.square", "验证码到了就能复制", "从屏幕顶部弹出，点一下就好。"),
        ("faceid", "应用锁", "把手机借给别人时也放心。"),
    ]

    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(Text("新版本带来了什么"))
            VStack(alignment: .leading, spacing: 17) {
                Image("Logo").resizable().scaledToFit().frame(width: 64, height: 64).frame(maxWidth: .infinity).accessibilityHidden(true)
                ForEach(Self.news, id: \.icon) { item in
                    HStack(alignment: .top, spacing: 15) {
                        Image(systemName: item.icon).font(.system(size: 24)).foregroundStyle(.brand).frame(width: 30).padding(.top, 3)
                            .accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(item.title).font(16, .bold)
                            Text(item.text).font(15).foregroundStyle(.ink2).lineSpacing(2)
                        }
                    }
                    .accessibilityElement(children: .combine)
                }
            }
            .padding(.horizontal, 24)
            .padding(.bottom, 14)
            SheetFooter { Button("知道了") { dismiss() }.buttonStyle(.wide()) }
        }
        .fittedSheet()
    }
}
