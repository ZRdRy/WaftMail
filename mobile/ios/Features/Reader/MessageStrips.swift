import SwiftUI

/// The line above a body: what was kept out of the mail, and the way off its mailing list.
struct MessageStrip: View {
    @Environment(AppModel.self) private var app
    let mail: MailBody
    let verdict: SecurityAnalysis?
    /// Set on the latest message, if its list can be left.
    var unsubscribe: (() -> Void)?

    private enum Note { case blocked, shown, trackers, nothing }

    private var note: Note {
        if mail.content.remotePictures > 0, !mail.showsPictures { return .blocked }
        if mail.wasAsked { return .shown }
        return mail.content.trackers > 0 && app.settings.blockTrackers ? .trackers : .nothing
    }

    var body: some View {
        if mail.phase == .ready, note != .nothing || unsubscribe != nil {
            HStack(spacing: 10) {
                switch note {
                case .blocked:
                    label("已屏蔽 \(mail.content.remotePictures) 张远程图片", icon: "eye.slash")
                    if unsubscribe == nil { Spacer(minLength: 0) }
                    button("显示") { withAnimation(Motion.standard) { mail.showPictures() } }
                case .shown:
                    label("已显示这封邮件的图片", icon: "photo")
                    if unsubscribe == nil { Spacer(minLength: 0) }
                    if canTrust { button("总是显示此发件人", action: trustSender) }
                case .trackers:
                    label("已拦截 \(mail.content.trackers) 个追踪像素", icon: "checkmark.shield")
                case .nothing: EmptyView()
                }
                if let unsubscribe {
                    Spacer(minLength: 0)
                    button("退订", action: unsubscribe)
                }
            }
            .padding(.top, 13)
        }
    }

    private func label(_ text: LocalizedStringKey, icon: String) -> some View {
        HStack(spacing: 6) {
            Image(systemName: icon).font(.system(size: 14, weight: .medium)).foregroundStyle(.ink3)
            Text(text).font(13.5).foregroundStyle(.ink2)
        }
    }

    private func button(_ title: LocalizedStringKey, action: @escaping () -> Void) -> some View {
        Button(action: action) { Text(title).font(14, .semibold).foregroundStyle(.brandText).lineLimit(1).contentShape(.rect.inset(by: -13)) }
            .buttonStyle(.pressable)
    }

    /// Junk and forged mail never gets a standing permission.
    private var canTrust: Bool { !mail.message.isSpam && !mail.isTrusted && verdict?.riskLevel != "danger" }

    private func trustSender() {
        let sender = mail.message.from
        app.attempt {
            try await app.core.allowImageSender(sender.email)
            withAnimation(Motion.standard) { mail.trust() }
            app.toasts.show("以后会显示 \(sender.displayName) 的图片", icon: "photo")
        }
    }
}

/// Offers the translation of mail in another language, and the way back.
struct TranslationBar: View {
    @Environment(AppModel.self) private var app
    @Environment(\.page) private var page
    let translation: MailTranslation

    var body: some View {
        if let language = Languages.name(translation.language) {
            HStack(spacing: 8) {
                Image(systemName: "translate").font(.system(size: 15, weight: .medium)).foregroundStyle(.brand)
                words(language).font(13.5).frame(maxWidth: .infinity, alignment: .leading)
                if app.router.isSideBySide, page != nil { button("对照", isQuiet: true, action: compare).task(getReady) }
                switch translation.state {
                case .original: button("翻译") { translation.translate(app) }
                case .working: button("停止") { translation.showOriginal() }
                case .translated: button("显示原文") { translation.showOriginal() }
                }
            }
            .padding(EdgeInsets(top: 9, leading: 14, bottom: 9, trailing: 10))
            .background(.brandSoft, in: .rect(cornerRadius: 16, style: .continuous))
            .padding(.top, 13)
            .onScene("lars", "trans-in-mail") { translation.translate(app) }
            .onScene("bilingual", "bilingual-letter", perform: compare)
        }
    }

    /// The page with both languages draws the mail twice, and should not be waited for.
    private func getReady() async {
        try? await Task.sleep(for: .seconds(1.2))
        if !Task.isCancelled { MailWebView.prepareSpare(for: 2) }
    }

    /// Both languages beside each other, for which there have to be two pages.
    private func compare() {
        guard case .thread(let ref) = page else { return }
        app.router.present(.bilingual(ref, messageId: translation.mail.message.id))
    }

    private func words(_ language: String) -> Text {
        switch translation.state {
        case .original: Text("这封邮件是\(language)")
        case .working: Text("正在翻译…")
        case .translated(let service): Text(plain: "译自\(language) · \(service)")
        }
    }

    private func button(_ title: LocalizedStringKey, isQuiet: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(14, .semibold)
                .foregroundStyle(isQuiet ? .brandText : .white)
                .fixedSize()
                .padding(.horizontal, 14)
                .frame(height: 32)
                .background(isQuiet ? .card.opacity(0.8) : .brand, in: .capsule)
                .contentShape(.rect.inset(by: -7))
        }
        .buttonStyle(.pressable)
    }
}

/// What the mail code thinks is wrong with the conversation, at its top.
struct RiskCard: View {
    @Environment(AppModel.self) private var app
    @Environment(\.colorScheme) private var colorScheme
    let message: MessageDetail
    let report: SecurityReport
    var markAsSpam: () -> Void

    var body: some View {
        let color = report.risk.color
        VStack(alignment: .leading, spacing: 13) {
            HStack(alignment: .top, spacing: 12) {
                Image(systemName: "exclamationmark.shield").font(.system(size: 25)).foregroundStyle(color)
                VStack(alignment: .leading, spacing: 2) {
                    Text(report.risk.title).font(16.5, .bold).foregroundStyle(color)
                    Text(report.warning).font(14.5).lineSpacing(1.5)
                }
            }
            HStack(spacing: 8) {
                button("查看详情", fill: .card.opacity(0.88), text: .ink) { app.router.present(.security(message)) }
                if !message.isSpam {
                    button("移入垃圾邮件", fill: .danger, text: colorScheme == .dark ? Color(hex: 0x2a0708) : .white, action: markAsSpam)
                }
            }
        }
        .padding(EdgeInsets(top: 15, leading: 16, bottom: 14, trailing: 16))
        .background(report.risk == .danger ? .dangerSoft : .amberSoft, in: .rect(cornerRadius: 24, style: .continuous))
        .padding(.top, 14)
        .padding(.bottom, 2)
    }

    private func button(_ title: LocalizedStringKey, fill: Color, text: Color, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).font(15, .semibold).foregroundStyle(text).frame(maxWidth: .infinity, minHeight: 42).background(fill, in: .capsule)
        }
        .buttonStyle(.pressable(0.97))
    }
}
