import AVFoundation
import PhotosUI
import SwiftUI

/// Everything that can go along: a photo taken now, one of the latest, any other, a file or a scan.
/// The grid of photos is the system's own. The app only gets to see what is chosen in it.
struct AttachmentPanel: View {
    var model: ComposeModel
    @State private var chosen: [PhotosPickerItem] = []
    @Environment(\.panelSpread) private var spread

    var body: some View {
        Group {
            if spread.isWide {
                PanelGrid(columns: 2, rows: [.share(1)]) {
                    PanelCells(columns: 2, rows: [.share(1), .share(1), .fixed(18)]) {
                        camera
                        library
                        PanelCell(name: "文件", sign: .icon("folder")) { open(.files) }
                        PanelCell(name: "扫描文稿", sign: .icon("text.viewfinder")) { open(.scanner) }
                        total.columns(2)
                    }
                    photos
                }
            } else {
                PanelGrid(columns: 4, rows: [.share(1), .fixed(58), .fixed(18)]) {
                    PanelCells(columns: 4, rows: [.share(1)]) {
                        VStack(spacing: 8) {
                            camera
                            library
                        }
                        photos.columns(3)
                    }
                    .columns(4)
                    PanelWideCell(name: Text("文件"), detail: Text("从“文件”App 选"), icon: "folder") { open(.files) }.columns(2)
                    PanelWideCell(name: Text("扫描文稿"), detail: Text("拍成 PDF"), icon: "text.viewfinder") { open(.scanner) }.columns(2)
                    total.columns(4)
                }
            }
        }
        .onChange(of: chosen) { old, new in model.takePhotos(old: old, new: new) }
        .onChange(of: model.files) { leaveOutRemoved() }
    }

    private var camera: some View { PanelCell(name: "拍照", sign: .icon("camera")) { takePhoto() } }

    private var library: some View { PanelCell(name: "照片图库", sign: .icon("photo")) { open(.photos) } }

    private var photos: some View {
        PhotosPicker(
            selection: $chosen, selectionBehavior: .continuous, matching: .any(of: [.images, .videos]), preferredItemEncoding: .compatible,
            photoLibrary: .shared()
        ) { EmptyView() }
            .photosPickerStyle(.inline)
            .photosPickerAccessoryVisibility(.hidden, edges: .all)
            .photosPickerDisabledCapabilities([.search, .collectionNavigation, .stagingArea, .selectionActions])
            .background(PanelCellStyle.ground)
            .clipShape(.rect(cornerRadius: 16, style: .continuous))
    }

    private var total: some View {
        sum.font(13).foregroundStyle(.ink3).lineLimit(1).minimumScaleFactor(0.8).frame(maxWidth: .infinity)
    }

    private var sum: Text {
        let count = model.files.count
        guard count > 0 else { return Text("附件合计最多 20 MB") }
        let size = (Double(model.filesSize) / 1_048_576).formatted(.number.precision(.fractionLength(1)))
        return Text("已加 \(count) 个，共 \(size) MB，最多 20 MB")
    }

    /// A photo that was taken out of the message is not chosen any more.
    private func leaveOutRemoved() {
        let kept = Set(model.files.compactMap(\.photo))
        let left = chosen.filter { $0.itemIdentifier.map(kept.contains) ?? true }
        if left != chosen { chosen = left }
    }

    private func open(_ extra: ComposeModel.Extra) {
        Haptic.tick()
        model.keyboard.closePanel { model.extra = extra }
    }

    private func takePhoto() {
        guard AVCaptureDevice.authorizationStatus(for: .video) != .denied else { return model.askForCamera() }
        open(.camera)
    }
}

extension ComposeModel {
    /// Adds what was chosen since, and takes out what is not chosen any more.
    func takePhotos(old: [PhotosPickerItem], new: [PhotosPickerItem]) {
        for item in old where !new.contains(item) {
            if let id = item.itemIdentifier, let file = files.first(where: { $0.photo == id }) { detach(file) }
        }
        for item in new where !old.contains(item) && !files.contains(where: { $0.photo != nil && $0.photo == item.itemIdentifier }) {
            let type = item.supportedContentTypes.first
            let name = type?.conforms(to: .movie) == true ? String(localized: "视频") : String(localized: "照片")
            attach("\(name).\(type?.preferredFilenameExtension ?? "jpg")", photo: item.itemIdentifier) { folder in
                guard let file = try await item.loadTransferable(type: PickedFile.self) else { throw CocoaError(.fileReadUnknown) }
                defer { try? FileManager.default.removeItem(at: file.url.deletingLastPathComponent()) }
                let copy = folder.appending(path: file.url.lastPathComponent)
                try FileManager.default.moveItem(at: file.url, to: copy)
                return copy
            }
        }
        Haptic.tick()
    }

    /// The camera was not allowed: only the settings of the phone can change that.
    func askForCamera() {
        app.toasts.ask(Question(title: "相机没有打开", text: "在系统设置里允许 Waft 使用相机，就能直接拍照和扫描文稿。", confirm: "打开设置") {
            if let settings = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(settings) }
        })
    }
}

/// A photo or video as the system hands it over: a file that is gone right afterwards.
private struct PickedFile: Transferable {
    var url: URL

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .image, importing: copy)
        FileRepresentation(importedContentType: .movie, importing: copy)
    }

    @Sendable nonisolated private static func copy(_ received: ReceivedTransferredFile) throws -> PickedFile {
        let folder = FileManager.default.temporaryDirectory.appending(path: "Compose/\(UUID().uuidString)", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let copy = folder.appending(path: received.file.lastPathComponent)
        try FileManager.default.copyItem(at: received.file, to: copy)
        return PickedFile(url: copy)
    }
}
