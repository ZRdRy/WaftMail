import Observation
import SwiftUI

/// Fetches the files attached to mail. The mail code keeps them under names of its own; what is
/// opened or shared is a copy with the name its sender gave it.
@Observable
final class MailFiles {
    static let shared = MailFiles()

    enum Fetched {
        case file(URL)
        /// Why to ask before opening it, in the mail code's words.
        case question(String)
    }

    /// The attachments on their way from the server.
    private(set) var busy: Set<String> = []

    @ObservationIgnored private var copies: [String: URL] = [:]
    @ObservationIgnored private var last: Task<Fetched, any Error>?
    @ObservationIgnored private var opened: URL?
    @ObservationIgnored private var isListening = false

    /// Opens an attachment with `show`, after asking when something about it is suspicious.
    func open(_ attachment: AttachmentInfo, in app: AppModel, show: @escaping (URL) -> Void) {
        app.attempt {
            switch try await self.fetch(attachment, confirmed: false, in: app) {
            case .file(let url): show(url)
            case .question(let reason):
                Haptic.warning()
                app.toasts.ask(Question(
                    title: "打开这个附件？", text: "\(CoreText.localized(reason))\n\n\(attachment.filename)", confirm: "继续打开", isDestructive: true
                ) {
                    app.attempt {
                        if case .file(let url) = try await self.fetch(attachment, confirmed: true, in: app) { show(url) }
                    }
                })
            }
        }
    }

    /// One at a time: the mail code says which file it opened, not which attachment it was.
    func fetch(_ attachment: AttachmentInfo, confirmed: Bool, in app: AppModel) async throws -> Fetched {
        if let copy = copies[attachment.id], FileManager.default.fileExists(atPath: copy.path) { return .file(copy) }
        listen(app)
        busy.insert(attachment.id)
        defer { busy.remove(attachment.id) }
        let earlier = last
        let task = Task { () -> Fetched in
            _ = await earlier?.result
            try Task.checkCancellation()
            opened = nil
            if let reason = try await app.core.openAttachment(attachment.id, confirmed: confirmed) { return .question(reason) }
            // The answer and the news of the file come on separate ways.
            for _ in 0..<150 where opened == nil { try await Task.sleep(for: .milliseconds(20)) }
            guard let opened else { throw CoreError(message: String(localized: "附件暂时无法打开，请重试")) }
            return .file(try await Self.copy(of: opened, for: attachment))
        }
        last = task
        let fetched = try await task.value
        if case .file(let url) = fetched { copies[attachment.id] = url }
        return fetched
    }

    private func listen(_ app: AppModel) {
        guard !isListening else { return }
        isListening = true
        // Copies of the last time the app ran.
        try? FileManager.default.removeItem(at: Self.folder)
        app.onEvent { [weak self] event in
            if case .openFile(let url) = event { self?.opened = url }
        }
    }

    private nonisolated static var folder: URL { FileManager.default.temporaryDirectory.appending(path: "Attachments") }

    @concurrent private nonisolated static func copy(of file: URL, for attachment: AttachmentInfo) async throws -> URL {
        let files = FileManager.default
        let folder = folder.appending(path: UUID().uuidString)
        try files.createDirectory(at: folder, withIntermediateDirectories: true)
        let copy = folder.appending(path: fileName(attachment))
        try files.copyItem(at: file, to: copy)
        return copy
    }

    /// The sender's name for it, fit for a file.
    nonisolated static func fileName(_ attachment: AttachmentInfo) -> String {
        let name = attachment.filename.components(separatedBy: CharacterSet(charactersIn: "/\\:").union(.controlCharacters)).joined(separator: "_")
            .trimmingCharacters(in: .whitespaces)
        let shown = name.hasPrefix(".") ? "_" + name.dropFirst() : name
        return shown.isEmpty ? String(localized: Words.oneAttachment) : String(shown.suffix(120))
    }

    // MARK: Keeping and sharing

    /// Puts copies in the app's folder in the Files app.
    func save(_ attachments: [AttachmentInfo], in app: AppModel) {
        app.attempt {
            var saved: [String] = []
            var problem: (any Error)?
            for attachment in attachments {
                self.busy.insert(attachment.id)
                do { saved.append(try await app.core.saveAttachment(attachment.id).name) } catch { problem = error }
                self.busy.remove(attachment.id)
            }
            if saved.isEmpty, let problem { throw problem }
            Haptic.success()
            if problem != nil {
                app.toasts.show("已保存 \(saved.count) 个附件，\(attachments.count - saved.count) 个未能保存", icon: "exclamationmark.circle", seconds: 6)
            } else if let only = saved.first, saved.count == 1 {
                app.toasts.show("已存到“文件”· \(only)", icon: "folder")
            } else {
                app.toasts.show("\(saved.count) 个附件已存到“文件”", icon: "folder")
            }
        }
    }

    func share(_ attachment: AttachmentInfo, in app: AppModel) {
        open(attachment, in: app) { ShareSheet.show([$0]) }
    }
}

extension CoreClient {
    /// Fetches an attachment if it is not on the phone. Returns why to ask before opening it;
    /// without a reason, `CoreEvent.openFile` brings the file.
    func openAttachment(_ id: String, confirmed: Bool) async throws -> String? {
        struct Request: Encodable { var attachmentId: String, confirmed: Bool }
        let answer = try await bridge.call("open_attachment", JSONEncoder().encode(Request(attachmentId: id, confirmed: confirmed)))
        return try JSONDecoder().decode(String?.self, from: answer)
    }
}

/// The system's share sheet, above whatever is on screen.
enum ShareSheet {
    static func show(_ items: [Any]) {
        guard let window = UIApplication.shared.connectedScenes.compactMap({ ($0 as? UIWindowScene)?.keyWindow }).first,
              var top = window.rootViewController else { return }
        while let next = top.presentedViewController, !next.isBeingDismissed { top = next }
        let sheet = UIActivityViewController(activityItems: items, applicationActivities: nil)
        sheet.popoverPresentationController?.sourceView = top.view
        top.present(sheet, animated: true)
    }
}
