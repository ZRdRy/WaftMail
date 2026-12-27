import SwiftUI
import UniformTypeIdentifiers

/// A file that goes with the message.
nonisolated struct ComposeFile: Identifiable, Equatable, Sendable {
    enum State: Equatable, Sendable {
        case reading
        case ready(ComposeAttachment)
    }

    let id: UUID
    var name: String
    var mimeType: String
    var size: Int?
    var state = State.reading
    /// The photo of the system's photo grid it came from, so that tapping it again takes it out.
    var photo: String?
    /// It stands for a file of the mail that is forwarded, until that has been fetched.
    var isAwaited = false

    init(name: String, mimeType: String = "application/octet-stream", size: Int? = nil, photo: String? = nil, isAwaited: Bool = false) {
        id = UUID()
        self.name = name
        self.mimeType = mimeType
        self.size = size
        self.photo = photo
        self.isAwaited = isAwaited
    }

    init(_ attachment: ComposeAttachment) {
        self.init(name: attachment.filename, mimeType: attachment.mimeType, size: attachment.size ?? attachment.dataBase64.utf8.count / 4 * 3)
        state = .ready(attachment)
    }

    var attachment: ComposeAttachment? {
        if case .ready(let attachment) = state { attachment } else { nil }
    }
}

/// The files of a message: reading them, and how much fits.
extension ComposeModel {
    /// All files together. Mail servers take little more than this.
    nonisolated static let sizeLimit = 20 * 1024 * 1024

    var filesSize: Int { files.reduce(0) { $0 + ($1.size ?? 0) } }

    var isReadingFiles: Bool { files.contains { $0.state == .reading } }

    /// Adds a file from anywhere. `load` puts a copy of it in the folder it is given; the copy is
    /// kept with the mail until the message is sent.
    func attach(_ name: String, photo: String? = nil, _ load: @escaping (URL) async throws -> URL) {
        let file = ComposeFile(name: name, mimeType: Self.mimeType(of: name), photo: photo)
        withAnimation(Motion.standard) { files.append(file) }
        // At once: something that was dropped is not to be had any more afterwards.
        Task.immediate { await read(file, load) }
    }

    /// Files chosen in the Files app.
    func attach(picked urls: [URL]) {
        for url in urls {
            attach(url.lastPathComponent) { folder in
                let isOpen = url.startAccessingSecurityScopedResource()
                defer { if isOpen { url.stopAccessingSecurityScopedResource() } }
                return try await Self.copy(url, to: folder)
            }
        }
    }

    /// Pictures that were pasted into the text.
    func attach(pasted providers: [NSItemProvider]) {
        for provider in providers {
            if let type = provider.registeredContentTypes.first(where: { $0.conforms(to: .image) }) { attach(provider, as: type) }
        }
    }

    /// Files, photos and pictures that were dropped on the page.
    func attach(dropped providers: [NSItemProvider]) {
        for provider in providers { if let type = provider.fileType { attach(provider, as: type) } }
    }

    private func attach(_ provider: NSItemProvider, as type: UTType) {
        let name = provider.fileName(as: type)
        attach(name) { folder in try await Self.copy(provider, type, to: folder.appending(path: name)) }
    }

    func attach(_ data: Data, name: String) {
        attach(name) { folder in
            let file = folder.appending(path: name)
            try data.write(to: file)
            return file
        }
    }

    func detach(_ file: ComposeFile) { withAnimation(Motion.standard) { files.removeAll { $0.id == file.id } } }

    private func read(_ file: ComposeFile, _ load: (URL) async throws -> URL) async {
        let folder = FileManager.default.temporaryDirectory.appending(path: "Compose/\(file.id.uuidString)", directoryHint: .isDirectory)
        defer { try? FileManager.default.removeItem(at: folder) }
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let copy = try await load(folder)
            let size = try copy.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
            guard filesSize + size <= Self.sizeLimit else {
                detach(file)
                Haptic.warning()
                return app.toasts.show("“\(copy.lastPathComponent)”太大了，附件合计最多 20 MB", icon: "exclamationmark.circle", seconds: 6)
            }
            let staged = try await core.stageAttachment(copy)
            update(file) {
                $0.name = copy.lastPathComponent
                $0.mimeType = Self.mimeType(of: copy.lastPathComponent)
                $0.size = staged.size
                $0.state = .ready(ComposeAttachment(
                    filename: $0.name, mimeType: $0.mimeType, dataBase64: "", stagedId: staged.stagedId, size: staged.size))
            }
        } catch {
            detach(file)
            guard !(error is CancellationError) else { return }
            Haptic.warning()
            app.toasts.show("没有读到“\(file.name)”，请重新选择", icon: "exclamationmark.circle", seconds: 6)
        }
    }

    private func update(_ file: ComposeFile, _ change: (inout ComposeFile) -> Void) {
        guard let index = files.firstIndex(where: { $0.id == file.id }) else { return }
        change(&files[index])
    }

    nonisolated static func mimeType(of name: String) -> String {
        let ending = (name as NSString).pathExtension
        return UTType(filenameExtension: ending)?.preferredMIMEType ?? "application/octet-stream"
    }

    @concurrent nonisolated private static func copy(_ url: URL, to folder: URL) async throws -> URL {
        let copy = folder.appending(path: url.lastPathComponent)
        var problem: NSError?
        var failure: (any Error)?
        // A file in iCloud is fetched first.
        NSFileCoordinator().coordinate(readingItemAt: url, options: .forUploading, error: &problem) { source in
            do {
                // A folder arrives as an archive.
                let target = source.pathExtension == url.pathExtension ? copy : copy.appendingPathExtension(source.pathExtension)
                try FileManager.default.copyItem(at: source, to: target)
            } catch {
                failure = error
            }
        }
        if let error = problem ?? failure { throw error }
        let files = try FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)
        guard let file = files.first else { throw CocoaError(.fileNoSuchFile) }
        return file
    }

    private static func copy(_ provider: NSItemProvider, _ type: UTType, to copy: URL) async throws -> URL {
        try await withCheckedThrowingContinuation { answer in
            _ = provider.loadFileRepresentation(for: type) { url, _, error in
                do {
                    guard let url else { throw error ?? CocoaError(.fileNoSuchFile) }
                    try FileManager.default.copyItem(at: url, to: copy)
                    answer.resume(returning: copy)
                } catch {
                    answer.resume(throwing: error)
                }
            }
        }
    }
}
