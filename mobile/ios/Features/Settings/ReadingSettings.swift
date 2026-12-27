import SwiftUI

/// How an open message looks, and what it may load or have checked.
struct ReadingSettings: View {
    @Environment(AppModel.self) private var app
    @State private var imageSenders: Int?
    @State private var reviewsWithAI = false

    var body: some View {
        SettingsFrame("阅读") {
            CellGroup(Text("文字大小")) {
                VStack(alignment: .leading, spacing: 10) {
                    Text("天气预报说周六放晴，早上七点出发怎么样？")
                        .font(17 * app.settings.textZoom)
                        .lineSpacing(5 * app.settings.textZoom)
                        .frame(maxWidth: .infinity, minHeight: 58, alignment: .topLeading)
                    TextSizeControl(zoom: app.binding(\.textZoom))
                }
                .padding(EdgeInsets(top: 18, leading: 16, bottom: 12, trailing: 16))
                .animation(Motion.quick, value: app.settings.textZoom)
            }
            CellGroup(Text("隐私")) {
                ToggleCell(Text("阻止远程图片"), detail: Text("需要时在邮件里点一下显示"), isOn: app.binding(\.blockRemoteImages))
                ToggleCell(Text("阻止跟踪器"), isOn: app.binding(\.blockTrackers))
                SettingsPageRow(Text("已允许显示图片的发件人"), value: imageSenders.map { Text($0, format: .number) }, page: .imageSenders)
            }
            CellGroup(Text(Words.display)) {
                ToggleCell(Text("深色模式下调暗邮件"), detail: Text("白底的邮件也变成深色"), isOn: app.binding(\.darkenMessages))
            }
            CellGroup(Text("AI 复核"), footer: Text("会把发件域名、脱敏摘录和链接域名发给你选的 AI 服务。风险等级始终由本机规则判断。")) {
                ToggleCell(Text("打开邮件时自动获取 AI 复核意见"), isOn: Binding { reviewsWithAI } set: { reviewWithAI($0) })
                if reviewsWithAI, !app.aiEnabled { SettingsActionRow(Text("先设置好 AI 服务"), action: app.openAISettings) { CellValue() } }
            }
        }
        .animation(Motion.standard, value: reviewsWithAI)
        .task {
            async let senders = app.core.allowedImageSenders()
            async let reviews = app.core.autoReviewSecurity()
            let shown = (senders: try? await senders.count, reviews: try? await reviews)
            withTransaction(.still) {
                imageSenders = shown.senders
                reviewsWithAI = shown.reviews ?? false
            }
        }
    }

    private func reviewWithAI(_ on: Bool) {
        reviewsWithAI = on
        app.attempt {
            do { try await app.core.setAutoReviewSecurity(on) } catch {
                reviewsWithAI = !on
                throw error
            }
        }
    }
}

/// Four sizes of text on a line, between a small and a large letter.
private struct TextSizeControl: View {
    @Binding var zoom: Double
    /// Where the finger holds the knob.
    @State private var held: CGFloat?

    private static let stops = [0.9, 1, 1.1, 1.25]
    private static let margin: CGFloat = 16

    var body: some View {
        HStack(spacing: 14) {
            Text("小").font(14)
            GeometryReader { place in line(place.size.width) }.frame(height: 44).padding(.vertical, -6)
            Text("大").font(20)
        }
        .foregroundStyle(.ink2)
        .sensoryFeedback(.selection, trigger: index)
        .accessibilityElement()
        .accessibilityLabel("文字大小")
        .accessibilityValue(Text(zoom, format: .percent.precision(.fractionLength(0))))
        .accessibilityAdjustableAction { direction in
            let next = direction == .increment ? index + 1 : index - 1
            if Self.stops.indices.contains(next) { zoom = Self.stops[next] }
        }
    }

    private func line(_ width: CGFloat) -> some View {
        let step = (width - 2 * Self.margin) / CGFloat(Self.stops.count - 1)
        return ZStack(alignment: .leading) {
            Capsule().fill(.wash2).frame(height: 3).padding(.horizontal, Self.margin)
            ForEach(Self.stops.indices, id: \.self) { stop in
                Circle().fill(.ink4).frame(width: 9, height: 9).offset(x: Self.margin + step * CGFloat(stop) - 4.5)
            }
            Circle()
                .fill(.white)
                .overlay { Circle().strokeBorder(Color.hairline, lineWidth: 0.5) }
                .shadow(color: Color(hex: 0x0a1020, opacity: 0.24), radius: 4, y: 2)
                .frame(width: 26, height: 26)
                .offset(x: (held ?? Self.margin + step * CGFloat(index)) - 13)
                .animation(held == nil ? Motion.quick : nil, value: index)
        }
        .frame(maxHeight: .infinity)
        .contentShape(.rect)
        .gesture(DragGesture(minimumDistance: 0)
            .onChanged { drag in
                let x = min(max(drag.location.x, Self.margin), width - Self.margin)
                // A tap only moves the knob to that stop; a drag takes it along.
                if abs(drag.translation.width) > 3 { held = x }
                zoom = Self.stops[Int(((x - Self.margin) / step).rounded())]
            }
            .onEnded { _ in withAnimation(Motion.quick) { held = nil } })
    }

    /// The stop nearest to the size, which the desktop app can also set in between.
    private var index: Int {
        Self.stops.indices.min { abs(Self.stops[$0] - zoom) < abs(Self.stops[$1] - zoom) } ?? 1
    }
}

/// The senders whose pictures always show.
struct ImageSendersPage: View {
    @Environment(AppModel.self) private var app
    @State private var senders: [String]?

    var body: some View {
        SettingsList("已允许显示图片") {
            if let senders, !senders.isEmpty {
                SettingsSection(footer: Text("左滑或点一下可以移除。")) {
                    ForEach(senders, id: \.self) { sender in
                        Button { remove(sender) } label: { Cell(Text(verbatim: sender)) }
                            .buttonStyle(.cell)
                            .accessibilityHint("移除")
                            .swipeToDelete("移除") { remove(sender) }
                    }
                }
            }
        }
        .overlay(alignment: .top) {
            if senders?.isEmpty == true {
                BlankState(Text("还没有允许任何发件人"), detail: Text("在邮件里显示图片后，点“总是显示此发件人”，就会记在这里"))
            }
        }
        .task {
            do { senders = try await app.core.allowedImageSenders() } catch is CancellationError {} catch { app.toasts.show(error: error) }
        }
    }

    private func remove(_ sender: String) {
        guard let at = senders?.firstIndex(of: sender) else { return }
        withAnimation(Motion.standard) { _ = senders?.remove(at: at) }
        app.attempt {
            do { try await app.core.revokeImageSender(sender) } catch {
                insert(sender, at: at)
                throw error
            }
        }
        app.toasts.show("已移除 \(sender)", icon: "eye.slash") {
            insert(sender, at: at)
            app.attempt { try await app.core.allowImageSender(sender) }
        }
    }

    private func insert(_ sender: String, at index: Int) {
        withAnimation(Motion.standard) { senders?.insert(sender, at: min(index, senders?.count ?? 0)) }
    }
}
