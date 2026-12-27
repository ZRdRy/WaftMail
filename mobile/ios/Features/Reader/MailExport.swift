import SwiftUI

/// Keeps a message outside Waft: as a file, or on the clipboard.
enum MailExport {
    /// The message as it could be opened by any mail app.
    static func saveOriginal(_ message: MessageDetail, in app: AppModel) {
        app.attempt {
            _ = try await app.core.exportEML(message.id)
            Haptic.success()
            app.toasts.show("原件已存到“文件”", icon: "arrow.down.doc")
        }
    }

    /// The words alone, as a text file.
    static func saveText(_ mail: MailBody, in app: AppModel) {
        app.attempt {
            await mail.load(app)
            if case .failed(let reason) = mail.phase { throw CoreError(message: reason) }
            let message = mail.message
            let title = message.subject.orNoSubject
            try await write("\(facts(of: message))\n\n\(mail.content.text)\n", named: title)
            Haptic.success()
            app.toasts.show("正文已存到“文件”", icon: "doc.text")
        }
    }

    static func copyFacts(_ message: MessageDetail, in app: AppModel) {
        UIPasteboard.general.string = facts(of: message)
        Haptic.tap()
        app.toasts.show("已拷贝发件人、主题和时间", icon: "square.on.square")
    }

    /// Who wrote it, what about and when.
    private static func facts(of message: MessageDetail) -> String {
        let sender = message.from.name.isEmpty ? message.from.email : "\(message.from.name) <\(message.from.email)>"
        return [sender, message.subject, date(of: message)].filter { !$0.isEmpty }.joined(separator: "\n")
    }

    /// Outside the app a date has to say the same years later.
    static func date(of message: MessageDetail) -> String {
        Date(ms: message.date).formatted(.dateTime.year().month().day().weekday(.abbreviated).hour().minute())
    }

    /// Into the app's folder in the Files app, beside the saved attachments, over nothing.
    @concurrent private nonisolated static func write(_ text: String, named title: String) async throws {
        let folder = Launch.filesFolder
        let words = title.components(separatedBy: CharacterSet(charactersIn: "/\\:").union(.controlCharacters)).joined(separator: " ")
            .trimmingCharacters(in: CharacterSet(charactersIn: ". ")).prefix(80)
        let name = words.isEmpty ? String(localized: Words.oneMessage) : String(words)
        for number in 1...999 {
            let file = folder.appending(path: number == 1 ? "\(name).txt" : "\(name) \(number).txt")
            do { return try Data(text.utf8).write(to: file, options: .withoutOverwriting) } catch CocoaError.fileWriteFileExists { continue }
        }
        throw CoreError(message: String(localized: "文件夹里同名的文件太多了"))
    }
}

/// How a message was sent: the text it is made of.
struct SourceSheet: View {
    @Environment(AppModel.self) private var app
    let message: MessageDetail

    @State private var source: String?
    @State private var problem: String?
    /// More than this only makes scrolling slow; the exported file has all of it.
    private static let limit = 200_000

    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(Text("原始邮件")) {
                GlassIconButton("拷贝", icon: "square.on.square") {
                    UIPasteboard.general.string = source
                    Haptic.tap()
                    app.toasts.show("已拷贝原始邮件", icon: "square.on.square")
                }
                .disabled(source == nil)
            }
            if let source {
                SourceText(text: String(source.prefix(Self.limit)))
                if source.count > Self.limit {
                    Text("这里只显示开头的部分，导出 .eml 可以看到全部。").font(13).foregroundStyle(.ink3).padding(.vertical, 10)
                }
            } else if let problem {
                BlankState(Text("读不到这封邮件的原文"), detail: Text(verbatim: problem)).padding(.top, 60)
            } else {
                Spacer()
            }
        }
        .sheetStyle()
        .presentationDetents([.large])
        .task {
            do { source = try await app.core.rawSource(message.id).replacing("\r\n", with: "\n") } catch { problem = error.localizedDescription }
        }
    }
}

/// Long text that lays out only what is in view.
private struct SourceText: UIViewRepresentable {
    var text: String

    func makeUIView(context: Context) -> UITextView {
        let view = UITextView(usingTextLayoutManager: true)
        view.isEditable = false
        view.backgroundColor = .clear
        view.textContainerInset = UIEdgeInsets(top: 4, left: 16, bottom: 30, right: 16)
        view.alwaysBounceVertical = true
        view.adjustsFontForContentSizeCategory = true
        view.font = UIFontMetrics(forTextStyle: .footnote).scaledFont(for: .monospacedSystemFont(ofSize: 12, weight: .regular))
        view.textColor = UIColor(.ink)
        return view
    }

    func updateUIView(_ view: UITextView, context: Context) {
        if view.text != text { view.text = text }
    }
}
