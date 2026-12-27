import QuickLook
import SwiftUI

/// The files that came with a message, below its text: photos as a grid, the rest in rows.
struct AttachmentList: View {
    @Environment(AppModel.self) private var app
    let message: MessageDetail
    let attachments: [AttachmentInfo]

    @State private var preview: URL?
    @State private var viewed: PhotoViewer.Start?
    @Namespace private var photos

    init(message: MessageDetail, mail: MailBody) {
        self.message = message
        // Pictures that stand in the text are not listed again.
        attachments = message.attachments.filter { !$0.isInline || (mail.phase == .ready && !mail.embeds($0)) }
    }

    var body: some View {
        let pictures = attachments.filter(\.isPhoto)
        let isAlbum = pictures.count > 1
        let files = isAlbum ? attachments.filter { !$0.isPhoto } : attachments
        VStack(alignment: .leading, spacing: 0) {
            if isAlbum {
                PhotoGrid(photos: pictures, namespace: photos) { viewed = .init(photos: pictures, index: $0) }
                    .padding(.top, 16)
                    .onScene("photos") { viewed = .init(photos: pictures, index: 2) }
                heading(Text("\(pictures.count) 张照片 · \(Self.size(of: pictures))"), all: pictures).padding(.top, 18)
            }
            if !files.isEmpty {
                heading(Text("\(files.count) 个附件"), all: files).padding(.top, 18)
                VStack(spacing: 8) { ForEach(files) { AttachmentRow(attachment: $0, message: message) { preview = $0 } } }
            }
        }
        .quickLookPreview($preview)
        .fullScreenCover(item: $viewed) { start in PhotoViewer(start: start, message: message, namespace: photos) }
    }

    private func heading(_ title: Text, all: [AttachmentInfo]) -> some View {
        HStack {
            title.font(13.5).foregroundStyle(.ink3)
            Spacer(minLength: 0)
            Button {
                if all.allSatisfy(\.isPhoto), all.count > 1 { PhotoLibrary.save(all, in: app) } else { MailFiles.shared.save(all, in: app) }
            } label: {
                Text(all.count > 1 ? "全部保存" : "保存").font(14).foregroundStyle(.brandText).contentShape(.rect.inset(by: -12))
            }
            .buttonStyle(.plain)
        }
        .padding(EdgeInsets(top: 0, leading: 2, bottom: 8, trailing: 2))
    }

    static func size(of attachments: [AttachmentInfo]) -> String {
        Int64(attachments.reduce(0) { $0 + $1.size }).formatted(.byteCount(style: .file))
    }
}

private struct AttachmentRow: View {
    @Environment(AppModel.self) private var app
    let attachment: AttachmentInfo
    let message: MessageDetail
    var show: (URL) -> Void

    var body: some View {
        let isBusy = MailFiles.shared.busy.contains(attachment.id)
        Button(action: open) {
            HStack(spacing: 12) {
                Image(systemName: fileIcon(filename: attachment.filename, mimeType: attachment.mimeType))
                    .font(.system(size: 20))
                    .foregroundStyle(.white)
                    .frame(width: 40, height: 48)
                    .background(attachment.tint, in: .rect(cornerRadius: 10, style: .continuous))
                VStack(alignment: .leading, spacing: 0) {
                    Text(verbatim: MailFiles.fileName(attachment)).font(15.5, .medium).foregroundStyle(.ink).lineLimit(1).truncationMode(.middle)
                    Text(verbatim: AttachmentList.size(of: [attachment])).font(13).foregroundStyle(.ink3)
                }
                Spacer(minLength: 0)
                if isBusy { ProgressView() }
            }
            .padding(EdgeInsets(top: 11, leading: 11, bottom: 11, trailing: 14))
            .background(.wash, in: .rect(cornerRadius: 20, style: .continuous))
        }
        .buttonStyle(.pressable(0.98))
        .disabled(isBusy)
        .onScene("pdf", perform: open)
        .accessibilityElement(children: .combine)
        .contextMenu {
            Button("预览", systemImage: "eye", action: open)
            Button("存到“文件”", systemImage: "folder") { MailFiles.shared.save([attachment], in: app) }
            Button("共享…", systemImage: "square.and.arrow.up") { MailFiles.shared.share(attachment, in: app) }
            Button("转发这个附件", systemImage: "arrowshape.turn.up.right", action: forward)
        }
        .dragsOut(attachment)
        .tint(.ink)
    }

    private func open() { MailFiles.shared.open(attachment, in: app, show: show) }

    /// A new message with this file only.
    private func forward() {
        app.attempt {
            let files = try await app.core.forwardAttachments(message.id)
            guard let file = files.first(where: { $0.filename == attachment.filename }) else {
                return app.router.compose(.forward(threadId: message.threadId, messageId: message.id, spam: message.isSpam))
            }
            app.router.compose(.restored(ComposeRequest(
                accountId: message.accountId, to: [], cc: [], bcc: [], subject: attachment.filename, htmlBody: "", textBody: "", attachments: [file]
            )))
        }
    }
}

extension AttachmentInfo {
    /// A picture the photo viewer can show.
    var isPhoto: Bool {
        ["image/jpeg", "image/png", "image/heic", "image/heif", "image/webp", "image/gif"].contains(mimeType.lowercased())
            || (mimeType == "application/octet-stream" && ["jpg", "jpeg", "png", "heic", "webp", "gif"].contains(kind))
    }

    private var kind: String { filename.split(separator: ".").last.map { $0.lowercased() } ?? "" }

    /// The colour of its tile, by kind.
    var tint: Color {
        switch kind {
        case "pdf": Color(hex: 0xe5484d)
        case "xls", "xlsx", "csv", "numbers": Color(hex: 0x1f9d57)
        case "ppt", "pptx", "key": Color(hex: 0xe0762b)
        case "doc", "docx", "pages": Color(hex: 0x2f6fe0)
        default: isPhoto || mimeType.hasPrefix("image/") ? Color(hex: 0x2f9fe0) : Color(hex: 0x7d8797)
        }
    }
}
