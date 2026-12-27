import SwiftUI

/// The body of a message, as tall as it needs to be. A letter stands on the page's own
/// background, a designed mail on a sheet of its own.
struct MailBodyView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.colorScheme) private var colorScheme
    @ScaledMetric(relativeTo: .body) private var typeSize = 100.0

    let message: MessageDetail
    /// Shared with the page around it, when that wants to translate or search the mail.
    var content: MailBody?
    /// How far a designed mail may reach into the margins at both sides.
    var bleed: CGFloat = 0

    @State private var own: MailBody?

    var body: some View {
        Group {
            if let mail = content ?? own { stage(mail) } else { Color.clear.frame(height: 1) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .task(id: Source(message: message.id, version: message.bodyVersion, shared: content.map(ObjectIdentifier.init))) {
            let mail = content ?? MailBody(message)
            if content == nil { own = mail }
            await mail.load(app)
        }
    }

    /// What the body on screen is read from.
    private struct Source: Equatable {
        var message: String
        var version: Int?
        var shared: ObjectIdentifier?
    }

    @ViewBuilder private func stage(_ mail: MailBody) -> some View {
        switch mail.phase {
        case .loading: MailPlaceholder(height: mail.height)
        case .ready: page(mail)
        case .failed(let reason): failure(reason, mail)
        }
    }

    private func page(_ mail: MailBody) -> some View {
        let sheet = RoundedRectangle(cornerRadius: mail.isSheet ? 20 : 0, style: .continuous), isOnSheet = mail.isSheet && mail.isDrawn
        return MailWebPage(mail: mail, page: setup(mail), actions: actions)
            .frame(height: max(mail.height, mail.isDrawn ? 1 : MailPlaceholder.least))
            .background { if isOnSheet { isDark(mail) ? Color(hex: 0x181818) : .white } }
            .clipShape(sheet)
            // The mail may bring a white ground of its own, which would cover the edge.
            .overlay { if isOnSheet { sheet.strokeBorder(.hairline, lineWidth: 0.5).allowsHitTesting(false) } }
            .padding(.horizontal, -bleed)
            .overlay(alignment: .top) { if !mail.isDrawn { MailPlaceholder(height: mail.height) } }
    }

    private func isDark(_ mail: MailBody) -> Bool { colorScheme == .dark && (mail.isDarkened ?? app.settings.darkenMessages) }

    private func setup(_ mail: MailBody) -> MailPage {
        MailPage(
            isDark: colorScheme == .dark, darkens: mail.isDarkened ?? app.settings.darkenMessages, showsRemote: mail.showsPictures,
            opensQuotes: mail.content.isAllQuote, openQuotes: mail.openQuotes, isBeside: mail.isBeside, bleed: bleed,
            textSize: Int((typeSize * app.settings.textZoom).rounded())
        )
    }

    private var actions: MailWebActions {
        MailWebActions(
            open: { MailLinks.open($0, words: $1, in: message, app: app) },
            translate: { app.router.present(.sentence($0, messageId: message.id)) },
            ask: app.aiEnabled ? { app.router.present(.ask(threadId: message.threadId, messageId: message.id, quote: $0)) } : nil
        )
    }

    private func failure(_ reason: String, _ mail: MailBody) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(plain: app.isOffline ? "这封邮件的正文不在手机上，连上网络后就能看到。" : "\(reason)").font(15).foregroundStyle(.ink2)
            Button { Task { await mail.load(app) } } label: {
                Text("重试").font(15, .semibold).foregroundStyle(.brandText).frame(minHeight: 44).contentShape(.rect)
            }
            .buttonStyle(.pressable)
        }
        .onChange(of: app.isOffline) { _, isOffline in
            if !isOffline { Task { await mail.load(app) } }
        }
    }
}

/// Stands where a body will be. Most are there at once, so it shows only after a moment.
private struct MailPlaceholder: View {
    static let least: CGFloat = 80
    var height: CGFloat
    @State private var isLate = false

    var body: some View {
        VStack(alignment: .leading, spacing: 13) {
            ForEach([1, 0.94, 0.6], id: \.self) { share in
                Capsule().fill(.wash).frame(height: 13).containerRelativeFrame(.horizontal) { width, _ in width * share * 0.86 }
            }
        }
        .opacity(isLate ? 1 : 0)
        .frame(maxWidth: .infinity, minHeight: max(height, Self.least), alignment: .topLeading)
        .accessibilityHidden(true)
        .task {
            try? await Task.sleep(for: .milliseconds(450))
            withAnimation(.easeOut(duration: 0.3)) { isLate = true }
        }
    }
}
