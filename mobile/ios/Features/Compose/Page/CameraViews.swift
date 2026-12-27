import SwiftUI
import UIKit
import VisionKit

/// The camera, for a photo that goes with the message.
struct CameraView: UIViewControllerRepresentable {
    var onPhoto: (UIImage) -> Void
    @Environment(\.dismiss) private var dismiss

    /// The simulator has none.
    static var isAvailable: Bool { UIImagePickerController.isSourceTypeAvailable(.camera) }

    func makeUIViewController(context: Context) -> UIImagePickerController {
        let camera = UIImagePickerController()
        if Self.isAvailable { camera.sourceType = .camera }
        camera.delegate = context.coordinator
        return camera
    }

    func updateUIViewController(_ camera: UIImagePickerController, context: Context) {}

    func makeCoordinator() -> Coordinator { Coordinator(owner: self) }

    final class Coordinator: NSObject, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
        private let owner: CameraView

        init(owner: CameraView) { self.owner = owner }

        func imagePickerController(_ picker: UIImagePickerController, didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]) {
            if let photo = info[.originalImage] as? UIImage { owner.onPhoto(photo) }
            owner.dismiss()
        }

        func imagePickerControllerDidCancel(_ picker: UIImagePickerController) { owner.dismiss() }
    }
}

/// Scanning paper. The pages arrive as pictures.
struct ScannerView: UIViewControllerRepresentable {
    var onScan: ([UIImage]) -> Void
    @Environment(\.dismiss) private var dismiss

    func makeUIViewController(context: Context) -> VNDocumentCameraViewController {
        let scanner = VNDocumentCameraViewController()
        scanner.delegate = context.coordinator
        return scanner
    }

    func updateUIViewController(_ scanner: VNDocumentCameraViewController, context: Context) {}

    func makeCoordinator() -> Coordinator { Coordinator(owner: self) }

    final class Coordinator: NSObject, VNDocumentCameraViewControllerDelegate {
        private let owner: ScannerView

        init(owner: ScannerView) { self.owner = owner }

        func documentCameraViewController(_ controller: VNDocumentCameraViewController, didFinishWith scan: VNDocumentCameraScan) {
            owner.onScan((0..<scan.pageCount).map(scan.imageOfPage))
            owner.dismiss()
        }

        func documentCameraViewControllerDidCancel(_ controller: VNDocumentCameraViewController) { owner.dismiss() }

        func documentCameraViewController(_ controller: VNDocumentCameraViewController, didFailWithError error: any Error) { owner.dismiss() }
    }
}

extension ComposeModel {
    func attachPhoto(_ photo: UIImage) {
        let name = freeName(String(localized: "照片"), "jpg")
        attach(name) { try await Self.write(photo, to: $0.appending(path: name)) }
    }

    func attachScan(_ pages: [UIImage]) {
        guard !pages.isEmpty else { return }
        let name = freeName(String(localized: "扫描件"), "pdf")
        attach(name) { try await Self.write(pages, to: $0.appending(path: name)) }
    }

    /// The name with a number, if there is already a file called that.
    private func freeName(_ name: String, _ ending: String) -> String {
        let taken = Set(files.map(\.name))
        return ([""] + (2...99).map { " \($0)" }).map { "\(name)\($0).\(ending)" }.first { !taken.contains($0) } ?? "\(name).\(ending)"
    }

    @concurrent nonisolated private static func write(_ photo: UIImage, to file: URL) async throws -> URL {
        guard let data = photo.jpegData(compressionQuality: 0.85) else { throw CocoaError(.fileWriteUnknown) }
        try data.write(to: file)
        return file
    }

    /// One page of the file for each picture, each as large as a sheet of paper is wide.
    @concurrent nonisolated private static func write(_ pages: [UIImage], to file: URL) async throws -> URL {
        let width = 595.0
        try UIGraphicsPDFRenderer(bounds: CGRect(x: 0, y: 0, width: width, height: 842)).writePDF(to: file) { context in
            for page in pages {
                let rect = CGRect(x: 0, y: 0, width: width, height: width * page.size.height / max(page.size.width, 1))
                context.beginPage(withBounds: rect, pageInfo: [:])
                // As a JPEG inside the PDF it is a tenth of the size.
                (page.jpegData(compressionQuality: 0.7).flatMap(UIImage.init) ?? page).draw(in: rect)
            }
        }
        return file
    }
}
