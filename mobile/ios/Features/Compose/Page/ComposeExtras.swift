import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

/// What opens over the page: contacts, the camera, files, the look before sending.
struct ComposeExtras: ViewModifier {
    @Bindable var model: ComposeModel
    @State private var photos: [PhotosPickerItem] = []
    @State private var link = ""

    func body(content: Content) -> some View {
        content
            .sheet(isPresented: isOpen(.contacts)) { ContactPicker(model: model) }
            .sheet(item: $model.doubts) { SendCheckSheet(model: model, doubts: $0) }
            .fullScreenCover(isPresented: isOpen(.camera)) { CameraView { model.attachPhoto($0) }.ignoresSafeArea() }
            .fullScreenCover(isPresented: isOpen(.scanner)) { ScannerView { model.attachScan($0) }.ignoresSafeArea() }
            .fileImporter(isPresented: isOpen(.files), allowedContentTypes: [.item, .folder], allowsMultipleSelection: true) { result in
                if case .success(let urls) = result { model.attach(picked: urls) }
            }
            .photosPicker(
                isPresented: isOpen(.photos), selection: $photos, matching: .any(of: [.images, .videos]), preferredItemEncoding: .compatible,
                photoLibrary: .shared())
            .onChange(of: photos) {
                guard !photos.isEmpty else { return }
                model.takePhotos(old: [], new: photos)
                photos = []
            }
            .alert("添加链接", isPresented: isOpen(.link)) { linkPrompt }
            .confirmationDialog("换个账号发", isPresented: isChoosingSender, titleVisibility: .visible) {
                ForEach(model.senderChoices) { account in
                    Button { model.setAccount(account.id) } label: { Text(verbatim: account.email) }
                }
            }
    }

    private func isOpen(_ extra: ComposeModel.Extra) -> Binding<Bool> {
        Binding { model.extra == extra } set: { if !$0, model.extra == extra { model.extra = nil } }
    }

    private var isChoosingSender: Binding<Bool> { Binding { !model.senderChoices.isEmpty } set: { if !$0 { model.senderChoices = [] } } }

    @ViewBuilder private var linkPrompt: some View {
        TextField(text: $link) { Text(verbatim: "https://") }.keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
        Button("添加") {
            if let address = LinkRules.address(link) { model.editor.setLink(address) }
            link = ""
            model.editor.focus()
        }
        Button("取消", role: .cancel) {
            link = ""
            model.editor.focus()
        }
    }
}

/// A typed web or mail address as a link.
nonisolated enum LinkRules {
    static func address(_ typed: String) -> String? {
        let text = HTMLText.trimmed(typed)
        guard !text.isEmpty, !text.contains(where: \.isWhitespace) else { return nil }
        if let scheme = text.firstMatch(of: #/^([A-Za-z][A-Za-z0-9+.\-]*):/#)?.1.lowercased() {
            if ["http", "https", "mailto", "tel"].contains(scheme) { return text }
            // `example.com:8080` has no scheme, although it looks like one.
            guard scheme.contains(".") else { return nil }
        }
        return AddressRules.isSendable(text) ? "mailto:\(text)" : "https://\(text)"
    }
}
