import SwiftUI
import UniformTypeIdentifiers

/// The people the user writes with: found by name, written to with a tap, carried over as CSV.
struct ContactsPage: View {
    @Environment(AppModel.self) private var app
    @State private var book: ContactBook?
    @State private var query = ""
    @State private var isImporting = false
    @State private var isExporting = false

    var body: some View {
        let found = book?.matching(query)
        SettingsList("联系人") {
            if let found, !found.frequent.isEmpty {
                let isAll = found.others.isEmpty
                SettingsSection(isAll ? nil : Text("常联系"), footer: isAll ? footer : nil, inset: 60) { rows(found.frequent) }
            }
            if let found, !found.others.isEmpty {
                SettingsSection(found.frequent.isEmpty ? nil : Text("其他人"), footer: footer, inset: 60) { rows(found.others) }
            }
        }
        .overlay { if found?.count == 0 { blank } }
        .searchable(text: $query, prompt: "姓名或邮箱")
        .toolbar { ToolbarItem(placement: .topBarTrailing) { menu } }
        .fileImporter(isPresented: $isImporting, allowedContentTypes: [.commaSeparatedText, .plainText]) { result in
            app.attempt { try await read(result.get()) }
        }
        .fileExporter(
            isPresented: $isExporting, document: CSVFile(text: book?.csv ?? ""), contentType: .commaSeparatedText, defaultFilename: String(localized: "Waft 联系人")
        ) { result in
            app.attempt {
                _ = try result.get()
                app.toasts.show("联系人已存到“文件”", icon: "square.and.arrow.down")
            }
        }
        .task(id: app.mailRevision) { await load() }
    }

    private var footer: Text? { query.isEmpty ? Text("联系人来自你的往来邮件。只存在这台手机上。") : nil }

    private func rows(_ people: [ContactBook.Person]) -> some View {
        ForEach(people) { person in
            Button { write(to: person) } label: {
                Cell(
                    Text(verbatim: person.name.isEmpty ? person.email : person.name),
                    detail: person.name.isEmpty ? nil : Text(verbatim: person.email)
                ) {
                    Avatar(name: person.name, email: person.email, size: 32)
                } trailing: {
                    Image(systemName: "square.and.pencil").font(.system(size: 20)).foregroundStyle(.brandText).accessibilityHidden(true)
                }
            }
            .buttonStyle(.cell)
            .accessibilityHint("写信")
            .contextMenu {
                Button("写信", systemImage: "square.and.pencil") { write(to: person) }
                Button("查看往来邮件", systemImage: "magnifyingglass") { app.router.push(.search(query: person.email)) }
                Button("拷贝地址", systemImage: "document.on.document") {
                    UIPasteboard.general.string = person.email
                    app.toasts.show("已拷贝 \(person.email)", icon: "document.on.document")
                }
            }
            .tint(.ink)
        }
    }

    @ViewBuilder private var blank: some View {
        if book?.count == 0 {
            BlankState(Text("还没有联系人"), detail: Text("和谁通过邮件，谁就会出现在这里。也可以从别处导入 CSV。"))
        } else {
            BlankState(Text(verbatim: String(localized: "没有找到“\(query)”")))
        }
    }

    private var menu: some View {
        Menu {
            Button("导入 CSV…", systemImage: "arrow.down.doc") { isImporting = true }
            Button("导出 CSV…", systemImage: "square.and.arrow.up") { isExporting = true }.disabled((book?.count ?? 0) == 0)
        } label: {
            Image(systemName: "ellipsis")
        }
        .tint(.ink)
        .accessibilityLabel("导入导出")
    }

    private func load() async {
        do { book = try await .load(from: app.core) } catch is CancellationError {} catch { app.toasts.show(error: error) }
    }

    private func write(to person: ContactBook.Person) {
        // In quotes, since a name may contain a comma.
        let name = person.name.replacing("\"", with: "")
        app.router.compose(.new(to: [name.isEmpty ? person.email : "\"\(name)\" <\(person.email)>"]))
    }

    // MARK: Importing

    private func read(_ file: URL) async throws {
        let csv = try await ContactFile.text(of: file)
        let found = try await app.core.previewContactImport(csv)
        guard found.added > 0 else {
            app.toasts.show(found.duplicates > 0 ? "这些人已经都在联系人里了" : "这个文件里没有可以导入的联系人", icon: "person.2")
            return
        }
        app.toasts.ask(Question(title: "导入 \(found.added) 位联系人？", text: skipped(found), confirm: "确认导入") {
            app.attempt {
                let imported = try await app.core.importContacts(csv)
                await load()
                app.toasts.show("已导入 \(imported.added) 位联系人", icon: "person.2")
            }
        })
    }

    private func skipped(_ found: ContactImport) -> LocalizedStringResource? {
        switch (found.duplicates, found.invalid) {
        case (0, 0): nil
        case (_, 0): "另有 \(found.duplicates) 位重复，会自动跳过。"
        case (0, _): "另有 \(found.invalid) 项无效，会自动跳过。"
        default: "另有 \(found.duplicates) 位重复、\(found.invalid) 项无效，会自动跳过。"
        }
    }
}

/// Reads a file the user picked.
private nonisolated enum ContactFile {
    enum Failure: LocalizedError {
        case tooLarge, unreadable

        var errorDescription: String? {
            switch self {
            case .tooLarge: String(localized: "这个文件太大了，联系人文件最多 5 MB。")
            case .unreadable: String(localized: "读不出这个文件。请先把它存成 UTF-8 编码的 CSV。")
            }
        }
    }

    @concurrent static func text(of file: URL) async throws -> String {
        let isOpen = file.startAccessingSecurityScopedResource()
        defer { if isOpen { file.stopAccessingSecurityScopedResource() } }
        if let size = try file.resourceValues(forKeys: [.fileSizeKey]).fileSize, size > 5 << 20 { throw Failure.tooLarge }
        guard let text = ContactBook.text(of: try Data(contentsOf: file)) else { throw Failure.unreadable }
        return text
    }
}

private nonisolated struct CSVFile: FileDocument {
    static let readableContentTypes = [UTType.commaSeparatedText]

    var text: String

    init(text: String) { self.text = text }

    init(configuration: ReadConfiguration) { text = "" }

    func fileWrapper(configuration: WriteConfiguration) -> FileWrapper { FileWrapper(regularFileWithContents: Data(text.utf8)) }
}
