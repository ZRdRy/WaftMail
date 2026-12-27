import SwiftUI

/// The name and the colour of a folder, or of a new one.
struct FolderSheet: View {
    /// `nil` until it is made.
    private let folder: Folder?
    private let accountId: String
    /// What goes into a new folder at once.
    private let threads: [ThreadSummary]
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var name: String
    @State private var color: String
    @State private var problem: String?
    @State private var isSaving = false
    @FocusState private var isNaming: Bool

    init(folder: Folder) {
        self.folder = folder
        accountId = folder.accountId
        threads = []
        _name = State(initialValue: folder.name)
        _color = State(initialValue: folder.color?.uppercased() ?? "")
    }

    init(newIn accountId: String, name: String, for threads: [ThreadSummary]) {
        folder = nil
        self.accountId = accountId
        self.threads = threads
        _name = State(initialValue: name)
        _color = State(initialValue: FolderColor.all[0].css)
    }

    var body: some View {
        VStack(spacing: 0) {
            // It stays open until the server has answered. Disabling all of it would take the keyboard
            // away, and a name that is refused is mended at once.
            SheetHeader(title, onClose: isSaving ? {} : nil) {
                if isSaving {
                    ProgressView()
                } else {
                    GlassIconButton("完成", icon: "checkmark", isProminent: true, action: save)
                }
            }
            if isEditable {
                CellGroup(footer: note) {
                    TextField(text: $name, prompt: Text("文件夹名称").foregroundStyle(.ink4)) { Text("文件夹名称") }
                        .font(17)
                        .focused($isNaming)
                        .submitLabel(.done)
                        .onSubmit(save)
                        .padding(.horizontal, 16)
                        .frame(minHeight: 52)
                }
            }
            HStack(spacing: 0) {
                ForEach(FolderColor.all) { choice in
                    if choice.css != FolderColor.all.first?.css { Spacer(minLength: 0) }
                    dot(choice)
                }
            }
            .padding(.horizontal, 26)
            .padding(.top, 4)
            .padding(.bottom, 26)
        }
        .fittedSheet()
        .interactiveDismissDisabled(isSaving)
        .task {
            // Once the sheet has come up, so the keyboard rises with nothing in its way.
            try? await Task.sleep(for: .milliseconds(350))
            isNaming = true
        }
    }

    /// The name of a label of the service itself is not the user's to change.
    private var isEditable: Bool { folder?.isEditable(in: app.account(accountId)) ?? true }

    private var title: Text {
        guard let folder else { return Text("新建文件夹") }
        return isEditable ? Text("重命名") : Text(verbatim: folder.name)
    }

    /// What went wrong; else where a new folder goes, for those who have several mailboxes.
    private var note: Text? {
        if let problem { return Text(verbatim: problem).foregroundStyle(.danger) }
        guard folder == nil, app.accounts.count > 1, let account = app.account(accountId) else { return nil }
        return Text("文件夹会建在“\(app.name(of: account))”里。")
    }

    private func dot(_ choice: FolderColor) -> some View {
        let isOn = color == choice.css
        let paint = Color(css: choice.css) ?? .brand
        return Button {
            Haptic.tick()
            withAnimation(Motion.quick) { color = choice.css }
        } label: {
            Circle().fill(paint).frame(width: 40, height: 40)
                .overlay { Circle().inset(by: -4.25).stroke(paint, lineWidth: 2.5).opacity(isOn ? 1 : 0) }
                .contentShape(.circle.inset(by: -4))
        }
        .buttonStyle(.pressable)
        .accessibilityLabel(Text(choice.name))
        .accessibilityAddTraits(isOn ? .isSelected : [])
    }

    private func save() {
        let wanted = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !isSaving else { return }
        guard !wanted.isEmpty else { return isNaming = true }
        isSaving = true
        problem = nil
        Task {
            defer { isSaving = false }
            do {
                if let folder { try await change(folder, to: wanted) } else { try await create(wanted) }
            } catch {
                Haptic.warning()
                withAnimation(Motion.standard) { problem = error.localizedDescription }
                isNaming = true
                await app.reload()
            }
        }
    }

    private func change(_ folder: Folder, to wanted: String) async throws {
        if !color.isEmpty, color != folder.color?.uppercased() { try await app.core.updateFolder(folder.id, color: color) }
        if wanted != folder.name { try await app.core.renameFolder(folder.id, to: wanted) }
        await app.reload()
        app.mailChanged()
        dismiss()
    }

    private func create(_ wanted: String) async throws {
        let made = try await app.mail.makeFolder(wanted, color: color, in: accountId)
        guard !threads.isEmpty else { return dismiss() }
        // The sheet below asked where to, and this is the answer.
        app.router.dismiss(.move(threads))
        app.mail.move(threads, to: made)
    }
}
