import ImageIO
import Network
import Photos
import SwiftUI

/// The photos of a message, three to a row with the first one large; two or four are of one size.
struct PhotoGrid: View {
    let photos: [AttachmentInfo]
    let namespace: Namespace.ID
    var open: (Int) -> Void

    var body: some View {
        GridLayout(spacing: 4) {
            ForEach(Array(photos.enumerated()), id: \.element.id) { index, photo in
                Button { open(index) } label: { PhotoTile(photo: photo, size: GridLayout.columns(photos.count) == 2 ? .medium : index == 0 ? .large : .small) }
                    .buttonStyle(.plain)
                    .matchedTransitionSource(id: photo.id, in: namespace)
                    .dragsOut(photo)
                    .accessibilityLabel(Text(verbatim: photo.filename))
            }
        }
        .clipShape(.rect(cornerRadius: 20, style: .continuous))
    }

    /// Squares in columns. In three of them, the first covers two by two and the next two stand
    /// beside it.
    private struct GridLayout: Layout {
        var spacing: CGFloat

        func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
            let width = proposal.width ?? 360, columns = Self.columns(subviews.count)
            let rows = columns == 2 ? subviews.count / 2 : max(2, (subviews.count + 3 + 2) / 3)
            return CGSize(width: width, height: CGFloat(rows) * side(width, columns) + CGFloat(rows - 1) * spacing)
        }

        func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
            let columns = Self.columns(subviews.count), side = side(bounds.width, columns)
            for (index, view) in subviews.enumerated() {
                // The large one takes the places of four.
                let place = switch (columns, index) {
                case (3, 1): 2
                case (3, 2): 5
                case (3, 3...): index + 3
                default: index
                }
                let (column, row) = (place % columns, place / columns)
                let length = columns == 3 && index == 0 ? side * 2 + spacing : side
                view.place(
                    at: CGPoint(x: bounds.minX + CGFloat(column) * (side + spacing), y: bounds.minY + CGFloat(row) * (side + spacing)),
                    proposal: ProposedViewSize(width: length, height: length)
                )
            }
        }

        static func columns(_ count: Int) -> Int { count == 2 || count == 4 ? 2 : 3 }

        private func side(_ width: CGFloat, _ columns: Int) -> CGFloat { (width - spacing * CGFloat(columns - 1)) / CGFloat(columns) }
    }
}

/// One photo in its square, small enough to scroll past.
struct PhotoTile: View {
    @Environment(AppModel.self) private var app
    @Environment(\.colorScheme) private var colorScheme
    let photo: AttachmentInfo
    var size: PhotoStore.Size
    @State private var image: UIImage?
    /// It is fetched when it is opened.
    @State private var isWaiting = false

    var body: some View {
        Color.wash2
            .overlay {
                if let image {
                    Image(uiImage: image).resizable().scaledToFill()
                        .background(colorScheme == .dark && image.mayHaveHoles ? Color.behindPicture : .clear)
                        .transition(.opacity)
                } else {
                    Image(systemName: isWaiting ? "arrow.down.circle" : "photo").font(.system(size: 22)).foregroundStyle(.ink4)
                }
            }
            .clipped()
            .contentShape(.rect)
            .task {
                guard image == nil else { return }
                let loaded = await PhotoStore.shared.image(of: photo, size, in: app)
                withAnimation(.easeOut(duration: 0.2)) { (image, isWaiting) = (loaded, loaded == nil) }
            }
    }
}

extension Color {
    /// Behind a picture on a dark ground. It only shows through the holes of one that has any, such
    /// as a logo drawn for light paper: both black and white can be seen on it.
    static let behindPicture = Color(red: 0.557, green: 0.557, blue: 0.576)
}

extension UIImage {
    /// Whether what lies behind it may be seen in places.
    var mayHaveHoles: Bool {
        switch cgImage?.alphaInfo {
        case nil, .some(.none), .noneSkipFirst, .noneSkipLast: false
        default: true
        }
    }
}

/// Decodes photos no larger than they are shown.
final class PhotoStore {
    /// The longer side in pixels, so that a photo fills a square of the grid or the whole screen.
    enum Size: Int, CaseIterable { case small = 500, medium = 720, large = 1000, full = 2800 }

    static let shared = PhotoStore()
    private let kept = NSCache<NSString, UIImage>()

    private init() { kept.totalCostLimit = 64 << 20 }

    func image(of photo: AttachmentInfo, _ size: Size, isWanted: Bool = false, in app: AppModel) async -> UIImage? {
        if let known = kept.object(forKey: Self.key(photo, size)) { return known }
        if !isWanted, await !Self.isSmallEnough(photo.size) { return nil }
        guard case .file(let url)? = try? await MailFiles.shared.fetch(photo, confirmed: isWanted, in: app),
              let image = await Self.read(url, side: size.rawValue) else { return nil }
        kept.setObject(image, forKey: Self.key(photo, size), cost: image.cgImage.map { $0.bytesPerRow * $0.height } ?? 0)
        return image
    }

    /// The largest that is at hand.
    func known(_ photo: AttachmentInfo) -> UIImage? {
        Size.allCases.reversed().lazy.compactMap { self.kept.object(forKey: Self.key(photo, $0)) }.first
    }

    private static func key(_ photo: AttachmentInfo, _ size: Size) -> NSString { "\(photo.id)/\(size.rawValue)" as NSString }

    /// To fetch it unasked. In Low Data Mode only little is.
    private static func isSmallEnough(_ size: Int) async -> Bool {
        for await path in NWPathMonitor() { return size <= (path.isConstrained ? 1 << 20 : 12 << 20) }
        return false
    }

    @concurrent private nonisolated static func read(_ url: URL, side: Int) async -> UIImage? {
        guard let source = CGImageSourceCreateWithURL(url as CFURL, [kCGImageSourceShouldCache: false] as CFDictionary) else { return nil }
        let options = [
            kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true, kCGImageSourceThumbnailMaxPixelSize: side,
        ] as [CFString: Any] as CFDictionary
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options).map { UIImage(cgImage: $0) }
    }
}

/// Saves photos of a mail where the user's other photos are.
enum PhotoLibrary {
    static func save(_ photos: [AttachmentInfo], in app: AppModel) {
        app.attempt {
            let access = await PHPhotoLibrary.requestAuthorization(for: .addOnly)
            guard access == .authorized || access == .limited else {
                return app.toasts.show("没有存入相册的权限", icon: "exclamationmark.circle", seconds: 6, undoTitle: "打开设置") {
                    if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
                }
            }
            var files: [URL] = []
            for photo in photos {
                if case .file(let url) = try await MailFiles.shared.fetch(photo, confirmed: true, in: app) { files.append(url) }
            }
            let ready = files
            try await PHPhotoLibrary.shared().performChanges { @Sendable in
                for file in ready { PHAssetCreationRequest.forAsset().addResource(with: .photo, fileURL: file, options: nil) }
            }
            Haptic.success()
            app.toasts.show(ready.count > 1 ? "\(ready.count) 张照片已存到相册" : "已存到相册", icon: "photo")
        }
    }
}
