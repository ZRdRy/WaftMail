import SwiftUI
import UniformTypeIdentifiers

extension View {
    /// Beside other pages, this file can be dragged out of its letter: into the message that is
    /// being written, or to another app.
    func dragsOut(_ attachment: AttachmentInfo) -> some View { modifier(DragsOut(attachment: attachment)) }
}

private struct DragsOut: ViewModifier {
    @Environment(AppModel.self) private var app
    let attachment: AttachmentInfo

    func body(content: Content) -> some View {
        if app.router.isSideBySide {
            content.onDrag { MailFiles.shared.provider(for: attachment, in: app) } preview: { FileCard(attachment: attachment) }
        } else {
            content
        }
    }
}

/// A file on its way, small enough not to hide where it goes: a photo as such, others with their name.
private struct FileCard: View {
    let attachment: AttachmentInfo

    var body: some View {
        // This is drawn once, so a photo has to be there already. It is on the page.
        if attachment.isPhoto, let photo = PhotoStore.shared.known(attachment) {
            Image(uiImage: photo)
                .resizable()
                .scaledToFill()
                .frame(width: 132, height: 132)
                .clipShape(.rect(cornerRadius: 16, style: .continuous))
                .contentShape(.dragPreview, .rect(cornerRadius: 16, style: .continuous))
        } else {
            named
        }
    }

    private var named: some View {
        HStack(spacing: 10) {
            Image(systemName: fileIcon(filename: attachment.filename, mimeType: attachment.mimeType))
                .font(.system(size: 16))
                .foregroundStyle(.white)
                .frame(width: 32, height: 38)
                .background(attachment.tint, in: .rect(cornerRadius: 8, style: .continuous))
            Text(verbatim: MailFiles.fileName(attachment)).font(14.5, .medium).foregroundStyle(.ink).lineLimit(1).truncationMode(.middle)
        }
        .padding(8)
        .padding(.trailing, 6)
        .frame(maxWidth: 260)
        .background(.raised)
        .contentShape(.dragPreview, .rect(cornerRadius: 14, style: .continuous))
    }
}

extension MailFiles {
    /// A file with the sender's name for it. It is fetched when it has been dropped somewhere.
    func provider(for attachment: AttachmentInfo, in app: AppModel) -> NSItemProvider {
        let name = Self.fileName(attachment)
        let type = UTType(filenameExtension: (name as NSString).pathExtension) ?? UTType(mimeType: attachment.mimeType) ?? .data
        let provider = NSItemProvider()
        provider.suggestedName = name
        provider.registerFileRepresentation(for: type) { done in
            let progress = Progress(totalUnitCount: 1)
            let work = Task { @MainActor in
                defer { progress.completedUnitCount = 1 }
                do {
                    // Like saving it, this does not open it, so there is nothing to ask.
                    guard case .file(let file) = try await self.fetch(attachment, confirmed: true, in: app) else { throw CocoaError(.fileReadUnknown) }
                    done(file, false, nil)
                } catch {
                    done(nil, false, error)
                }
            }
            progress.cancellationHandler = { work.cancel() }
            return progress
        }
        return provider
    }
}
