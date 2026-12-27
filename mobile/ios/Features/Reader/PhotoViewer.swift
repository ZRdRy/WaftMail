import SwiftUI

/// The photos of a message on the whole screen: swipe to the next one, pinch or tap twice to
/// look closer, drag down to put them away. On a display that is folded, the photo stands on one
/// half like in a frame, and all of them lie on the other.
struct PhotoViewer: View {
    struct Start: Identifiable {
        let id = UUID()
        var photos: [AttachmentInfo]
        var index: Int
    }

    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let start: Start
    let message: MessageDetail
    let namespace: Namespace.ID

    @State private var shown: String?
    @State private var isZoomed = false
    @State private var showsControls = true
    @State private var isFolded = false

    private var index: Int { start.photos.firstIndex { $0.id == shown } ?? start.index }
    private var photo: AttachmentInfo { start.photos[index] }

    var body: some View {
        GeometryReader { space in
            let fold = space.fold.flatMap { $0.isBent ? $0 : nil }, isStacked = fold?.isUpright == false
            TwoPages(
                isStacked: isStacked, ends: (isStacked ? fold?.frame.minY : fold?.frame.minX) ?? 0,
                begins: (isStacked ? fold?.frame.maxY : fold?.frame.maxX) ?? 0
            ) {
                ZStack {
                    if fold != nil {
                        PhotoTable(photos: start.photos, shown: $shown) { caption }
                            .padding(isStacked ? [.horizontal, .bottom] : [.top, .leading, .bottom], space.safeAreaInsets)
                    }
                }
                pages
            }
            .onChange(of: fold != nil, initial: true) { isFolded = $1 }
        }
        .ignoresSafeArea()
        .background(.black)
        .overlay(alignment: .top) { if showsControls { controls } }
        .overlay(alignment: .bottom) { if showsControls, !isFolded { caption.padding(.bottom, 14) } }
        .statusBar(light: true, hidden: !showsControls)
        // Not the preferred one: that would redraw the page below as well.
        .environment(\.colorScheme, .dark)
        .navigationTransition(.zoom(sourceID: photo.id, in: namespace))
        .onAppear { shown = start.photos[start.index].id }
        .sensoryFeedback(.selection, trigger: index)
    }

    private var pages: some View {
        ScrollView(.horizontal) {
            LazyHStack(spacing: 16) {
                ForEach(start.photos) { photo in
                    PhotoPage(photo: photo, isZoomed: $isZoomed) { withAnimation(.easeOut(duration: 0.2)) { showsControls.toggle() } }
                        .containerRelativeFrame([.horizontal, .vertical])
                }
            }
            .scrollTargetLayout()
        }
        .scrollTargetBehavior(.viewAligned(limitBehavior: .always))
        .scrollPosition(id: $shown)
        .scrollIndicators(.hidden)
        .scrollDisabled(isZoomed)
    }

    private var controls: some View {
        HStack {
            GlassIconButton("关闭", icon: "xmark") { dismiss() }
            Spacer()
            Menu {
                Button("存到相册", systemImage: "photo") { PhotoLibrary.save([photo], in: app) }
                Button("存到“文件”", systemImage: "folder") { MailFiles.shared.save([photo], in: app) }
                Button("共享…", systemImage: "square.and.arrow.up") { MailFiles.shared.share(photo, in: app) }
            } label: {
                GlassIcon("square.and.arrow.up")
            }
            .buttonStyle(.plain)
            .tint(.ink)
            .accessibilityLabel("共享")
        }
        .padding(.horizontal, 16)
        .padding(.top, 8)
        .transition(.opacity)
    }

    private var caption: some View {
        VStack(spacing: 2) {
            Text(verbatim: message.from.displayName).font(17, .semibold).foregroundStyle(.white)
            Text(verbatim: "\(photo.filename) · \(index + 1) / \(start.photos.count)")
                .font(13.5)
                .monospacedDigit()
                .foregroundStyle(.white.opacity(0.65))
        }
        .lineLimit(1)
        .padding(.horizontal, 24)
        .accessibilityElement(children: .combine)
        .transition(.opacity)
    }
}

/// All photos of the message, laid out to choose the one that stands in the frame.
private struct PhotoTable<Caption: View>: View {
    let photos: [AttachmentInfo]
    @Binding var shown: String?
    @ViewBuilder var caption: Caption

    var body: some View {
        ScrollView {
            caption.padding(.top, 22).padding(.bottom, 18)
            if photos.count > 1 {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 112), spacing: 8)], spacing: 8) {
                    ForEach(photos) { photo in
                        Button { withAnimation(Motion.standard) { shown = photo.id } } label: {
                            PhotoTile(photo: photo, size: .small)
                                .aspectRatio(1, contentMode: .fit)
                                .clipShape(.rect(cornerRadius: 14, style: .continuous))
                                .overlay {
                                    if photo.id == shown { RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(.white, lineWidth: 3) }
                                }
                        }
                        .buttonStyle(.pressable)
                        .accessibilityLabel(Text(verbatim: photo.filename))
                        .accessibilityAddTraits(photo.id == shown ? .isSelected : [])
                    }
                }
                .padding(.horizontal, 20)
                .padding(.bottom, 20)
            }
        }
        .scrollBounceBehavior(.basedOnSize)
    }
}

private extension View {
    func padding(_ edges: Edge.Set, _ insets: EdgeInsets) -> some View {
        padding(EdgeInsets(
            top: edges.contains(.top) ? insets.top : 0, leading: edges.contains(.leading) ? insets.leading : 0,
            bottom: edges.contains(.bottom) ? insets.bottom : 0, trailing: edges.contains(.trailing) ? insets.trailing : 0
        ))
    }
}

private struct PhotoPage: View {
    @Environment(AppModel.self) private var app
    let photo: AttachmentInfo
    @Binding var isZoomed: Bool
    var onTap: () -> Void

    @State private var image: UIImage?
    @State private var failed = false

    var body: some View {
        ZStack {
            if let image {
                ZoomingPhoto(image: image, isZoomed: $isZoomed, onTap: onTap)
            } else if failed {
                BlankState(Text("这张照片暂时打不开"))
            } else {
                ProgressView().tint(.white)
            }
        }
        .task {
            // What the grid shows is there at once; the sharp picture follows.
            image = PhotoStore.shared.known(photo)
            let sharp = await PhotoStore.shared.image(of: photo, .full, isWanted: true, in: app)
            if let sharp { image = sharp }
            failed = image == nil
        }
        .accessibilityLabel(Text(verbatim: photo.filename))
        .accessibilityAddTraits(.isImage)
    }
}

/// A picture in the system's own scroll view, which zooms the way photos do everywhere.
private struct ZoomingPhoto: UIViewRepresentable {
    var image: UIImage
    @Binding var isZoomed: Bool
    var onTap: () -> Void

    func makeUIView(context: Context) -> ZoomView {
        let view = ZoomView()
        view.delegate = context.coordinator
        return view
    }

    func updateUIView(_ view: ZoomView, context: Context) {
        context.coordinator.parent = self
        view.onTap = onTap
        view.show(image)
    }

    func makeCoordinator() -> Coordinator { Coordinator(parent: self) }

    final class Coordinator: NSObject, UIScrollViewDelegate {
        var parent: ZoomingPhoto

        init(parent: ZoomingPhoto) { self.parent = parent }

        func viewForZooming(in scrollView: UIScrollView) -> UIView? { (scrollView as? ZoomView)?.picture }

        func scrollViewDidZoom(_ scrollView: UIScrollView) {
            (scrollView as? ZoomView)?.center()
            let isZoomed = scrollView.zoomScale > 1.01
            if parent.isZoomed != isZoomed { parent.isZoomed = isZoomed }
        }
    }

    final class ZoomView: UIScrollView {
        let picture = UIImageView()
        var onTap: (() -> Void)?
        private var fittedTo = CGSize.zero

        init() {
            super.init(frame: .zero)
            maximumZoomScale = 5
            showsHorizontalScrollIndicator = false
            showsVerticalScrollIndicator = false
            contentInsetAdjustmentBehavior = .never
            picture.contentMode = .scaleAspectFit
            addSubview(picture)
            let twice = UITapGestureRecognizer(target: self, action: #selector(tappedTwice))
            twice.numberOfTapsRequired = 2
            let once = UITapGestureRecognizer(target: self, action: #selector(tapped))
            once.require(toFail: twice)
            addGestureRecognizer(twice)
            addGestureRecognizer(once)
        }

        @available(*, unavailable) required init?(coder: NSCoder) { fatalError("not used") }

        func show(_ image: UIImage) {
            guard picture.image !== image else { return }
            picture.image = image
            picture.backgroundColor = image.mayHaveHoles ? UIColor(.behindPicture) : nil
            setNeedsLayout()
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            // Dragging a photo that is not enlarged belongs to the pages and to putting it away.
            panGestureRecognizer.isEnabled = zoomScale > 1.01
            guard let size = picture.image?.size, bounds.size != fittedTo, zoomScale == 1, bounds.width > 0 else { return }
            fittedTo = bounds.size
            let scale = min(bounds.width / size.width, bounds.height / size.height)
            picture.frame = CGRect(x: 0, y: 0, width: size.width * scale, height: size.height * scale)
            contentSize = picture.frame.size
            center()
        }

        func center() {
            let across = max(0, (bounds.width - picture.frame.width) / 2), down = max(0, (bounds.height - picture.frame.height) / 2)
            contentInset = UIEdgeInsets(top: down, left: across, bottom: down, right: across)
        }

        @objc private func tapped() { onTap?() }

        @objc private func tappedTwice(_ tap: UITapGestureRecognizer) {
            guard zoomScale < 1.01 else { return setZoomScale(1, animated: true) }
            let place = tap.location(in: picture)
            let size = CGSize(width: bounds.width / 2.5, height: bounds.height / 2.5)
            zoom(to: CGRect(x: place.x - size.width / 2, y: place.y - size.height / 2, width: size.width, height: size.height), animated: true)
        }
    }
}
