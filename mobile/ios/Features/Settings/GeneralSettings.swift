import SwiftUI

/// How the app looks, and what happens to a message once it has been dealt with.
struct GeneralSettings: View {
    @Environment(AppModel.self) private var app
    @Environment(\.openURL) private var openURL

    var body: some View {
        @Bindable var prefs = app.prefs
        SettingsFrame("通用") {
            CellGroup(Text("外观")) { AppearanceChoice(theme: app.binding(\.theme)) }
            CellGroup(Text("列表")) {
                DensityChoice(density: app.binding(\.listDensity))
                // A compact row has room for one line only.
                if app.settings.listDensity != "list" {
                    SettingsMenuRow(Text("正文预览"), choices: [
                        SettingsChoice(0, Text("不显示")), SettingsChoice(1, Text("1 行")), SettingsChoice(2, Text("2 行")),
                    ], selection: $prefs.previewLines)
                }
            }
            .animation(Motion.standard, value: app.settings.listDensity)
            CellGroup {
                // iOS keeps the language of each app in its own settings.
                Button { if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) } } label: {
                    Cell(Text("界面语言")) { CellValue(Text(verbatim: languageName)) }
                }
                .buttonStyle(.cell)
                .accessibilityHint("在系统设置里选择")
            }
            CellGroup(Text("看完一封以后")) {
                ToggleCell(Text("打开邮件时自动标为已读"), isOn: app.binding(\.markReadOnOpen))
                SettingsMenuRow(Text("归档或删除后"), choices: [
                    SettingsChoice(.list, Text("返回列表")), SettingsChoice(.next, Text("打开下一封")),
                ], selection: $prefs.afterDone)
                ToggleCell(Text("回复后自动归档"), detail: Text("发送后把这封移出收件箱"), isOn: app.binding(\.archiveAfterReply))
                ToggleCell(Text("移到废纸篓前先确认"), detail: Text("关闭时直接移走，可以撤销"), isOn: app.binding(\.confirmBeforeTrash))
            }
            CellGroup {
                SettingsPageRow(Text("外接键盘快捷键"), tile: TileIcon("keyboard", Color(hex: 0x8a8f9c)), page: .shortcuts)
            }
        }
    }

    /// The interface language, in its own words.
    private var languageName: String {
        let code = Bundle.main.preferredLocalizations.first ?? "zh-Hans"
        return Locale(identifier: code).localizedString(forIdentifier: code) ?? code
    }
}

/// Light, dark, or as the phone: three small phones to choose from.
private struct AppearanceChoice: View {
    @Binding var theme: String

    var body: some View {
        PictureChoice(options: ["system", "light", "dark"], selection: $theme) { option in
            switch option {
            case "light": PhonePicture(isDark: false)
            case "dark": PhonePicture(isDark: true)
            default: PhonePicture(isDark: false).overlay { PhonePicture(isDark: true).mask { SlantedHalf() } }
            }
        } name: { option in
            switch option {
            case "light": Text("浅色")
            case "dark": Text("深色")
            default: Text("跟随系统")
            }
        }
    }
}

/// Rows with a face and a preview, or one line each.
private struct DensityChoice: View {
    @Binding var density: String

    var body: some View {
        PictureChoice(options: ["card", "list"], selection: $density) { option in
            VStack(alignment: .leading, spacing: 0) {
                if option == "card" { roomy } else { compact }
            }
            .padding(12)
            .frame(width: 112, height: 84)
            .overlay { RoundedRectangle(cornerRadius: 17, style: .continuous).strokeBorder(Color.hairline, lineWidth: 1) }
        } name: { option in
            option == "card" ? Text("舒适") : Text("紧凑")
        }
    }

    @ViewBuilder private var roomy: some View {
        ForEach(0..<3) { row in
            if row > 0 { Spacer(minLength: 0) }
            HStack(alignment: .top, spacing: 6) {
                Circle().fill(Color(hex: 0x9cc4ff)).frame(width: 13, height: 13)
                VStack(alignment: .leading, spacing: 3) {
                    RoundedRectangle(cornerRadius: 2).fill(.ink4).frame(width: 41, height: 4.5)
                    RoundedRectangle(cornerRadius: 2).fill(.wash2).frame(height: 4.5)
                }
            }
        }
    }

    @ViewBuilder private var compact: some View {
        ForEach(0..<5) { row in
            if row > 0 { Spacer(minLength: 0) }
            RoundedRectangle(cornerRadius: 2).fill(.wash2).frame(height: 4.5)
        }
    }
}

/// Pictures side by side, each with its name and a mark below; one of them is chosen.
private struct PictureChoice<Picture: View>: View {
    var options: [String]
    @Binding var selection: String
    @ViewBuilder var picture: (String) -> Picture
    var name: (String) -> Text

    var body: some View {
        HStack(spacing: 0) {
            ForEach(options, id: \.self) { option in
                Button { selection = option } label: {
                    VStack(spacing: 8) {
                        picture(option).accessibilityHidden(true)
                        name(option).font(14.5)
                        mark(isOn: option == selection)
                    }
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(.pressable(0.97))
                .accessibilityAddTraits(option == selection ? .isSelected : [])
            }
        }
        .padding(.horizontal, 12)
        .padding(.top, 16)
        .padding(.bottom, 14)
        .sensoryFeedback(.selection, trigger: selection)
        .animation(Motion.quick, value: selection)
    }

    private func mark(isOn: Bool) -> some View {
        ZStack {
            Circle().strokeBorder(.ink4, lineWidth: 1.6).opacity(isOn ? 0 : 1)
            Circle().fill(.brand).overlay {
                Image(systemName: "checkmark").font(.system(size: 11, weight: .bold)).foregroundStyle(.white)
            }
            .scaleEffect(isOn ? 1 : 0.6)
            .opacity(isOn ? 1 : 0)
        }
        .frame(width: 22, height: 22)
        .accessibilityHidden(true)
    }
}

private struct PhonePicture: View {
    var isDark: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            bar(Color(hex: 0x2563eb), width: 34)
            bar(Color(hex: isDark ? 0x2b2f39 : 0xe8edf5))
            bar(Color(hex: isDark ? 0x2b2f39 : 0xe8edf5))
        }
        .padding(.top, 26)
        .padding(.horizontal, 9)
        .frame(width: 74, height: 112, alignment: .topLeading)
        .background(Color(hex: isDark ? 0x16181d : 0xffffff), in: .rect(cornerRadius: 17, style: .continuous))
        .overlay { RoundedRectangle(cornerRadius: 17, style: .continuous).strokeBorder(Color.hairline, lineWidth: 1) }
    }

    private func bar(_ color: Color, width: CGFloat? = nil) -> some View {
        RoundedRectangle(cornerRadius: 5, style: .continuous).fill(color).frame(width: width, height: 13)
    }
}

/// The right half of a picture, cut along a slanted line.
private struct SlantedHalf: Shape {
    func path(in rect: CGRect) -> Path {
        let lean = rect.height / 2 * tan(25 * CGFloat.pi / 180)
        var path = Path()
        path.move(to: CGPoint(x: rect.midX + lean, y: rect.minY))
        path.addLine(to: CGPoint(x: rect.maxX, y: rect.minY))
        path.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY))
        path.addLine(to: CGPoint(x: rect.midX - lean, y: rect.maxY))
        path.closeSubpath()
        return path
    }
}
