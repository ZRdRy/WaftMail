import SwiftUI

/// The formats of the text. Those at the caret are blue.
struct FormatPanel: View {
    var editor: Editor

    var body: some View {
        PanelGrid(columns: 4, rows: [.share(0.74, least: 50), .share(1), .share(1)]) {
            style("大标题", size: 20, .bold, .heading(1))
            style("标题", size: 18, .bold, .heading(2))
            style("小标题", size: 16.5, .semibold, .heading(3))
            style("正文", size: 16.5, .regular, .body)
            look("粗体", "bold", .bold, isOn: !isHeading)
            look("斜体", "italic", .italic)
            look("下划线", "underline", .underline)
            block("引用", "text.quote", .quote)
            block("列表", "list.bullet", .bullets)
            block("编号", "list.number", .numbers)
            block("代码块", "chevron.left.forwardslash.chevron.right", .code)
            PanelCell(name: "分隔线", sign: .icon("minus")) { act { editor.insertRule() } }
        }
    }

    /// Headings are bold anyway.
    private var isHeading: Bool { if case .heading = editor.formats.line.kind { true } else { false } }

    private func style(_ name: LocalizedStringResource, size: CGFloat, _ weight: Font.Weight, _ format: LineFormat) -> some View {
        let isOn = format.isOn(editor.formats.line)
        return Button { act { editor.toggle(format) } } label: {
            Text(name).font(size, weight).lineLimit(1).minimumScaleFactor(0.6).padding(.horizontal, 6).foregroundStyle(isOn ? .brand : .ink)
        }
        .buttonStyle(PanelCellStyle())
        .accessibilityAddTraits(isOn ? .isSelected : [])
    }

    private func look(_ name: LocalizedStringResource, _ icon: String, _ look: RichLooks, isOn mayBeOn: Bool = true) -> some View {
        PanelCell(name: name, sign: .icon(icon), isOn: mayBeOn && editor.formats.looks.contains(look)) { act { editor.toggle(look) } }
    }

    private func block(_ name: LocalizedStringResource, _ icon: String, _ format: LineFormat) -> some View {
        PanelCell(name: name, sign: .icon(icon), isOn: format.isOn(editor.formats.line)) { act { editor.toggle(format) } }
    }

    private func act(_ change: () -> Void) {
        Haptic.tick()
        change()
        editor.follow()
    }
}
