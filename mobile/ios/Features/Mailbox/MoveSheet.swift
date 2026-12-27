import SwiftUI

/// Asks where conversations should go: the boxes, the folders used last, and all the others.
struct MoveSheet: View {
    let threads: [ThreadSummary]
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @State private var targets: MoveChoices?
    @State private var query = ""
    @FocusState private var isSearching: Bool

    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(threads.count > 1 ? Text("移动 \(threads.count) 封") : Text("移动到")) {
                if let mailbox {
                    GlassIconButton("新建文件夹", icon: "folder.badge.plus") {
                        // What was looked for in vain is what the new one is to be called.
                        let isMissing = targets?.matches(query).isEmpty == true
                        app.router.present(.newFolder(accountId: mailbox.id, name: isMissing ? query : "", threads: threads))
                    }
                }
            }
            if let targets {
                if targets.needsSearch { searchField }
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        if query.trimmingCharacters(in: .whitespaces).isEmpty { sections(targets) } else { results(targets.matches(query)) }
                    }
                    .padding(.top, 4)
                    .padding(.bottom, 18)
                }
                .scrollIndicators(.hidden)
                .scrollDismissesKeyboard(.immediately)
            }
        }
        .sheetStyle()
        .presentationDetents(targets?.needsSearch == true ? [.height(520), .large] : [.height(520)])
        .task { targets = await MoveChoices(threads, app: app) }
    }

    /// Where a new folder would be: mail of several mailboxes has no folder in common that could be made.
    private var mailbox: Account? {
        let ids = Set(threads.map(\.accountId))
        return ids.count == 1 ? app.account(ids.first).flatMap { $0.canHaveFolders ? $0 : nil } : nil
    }

    @ViewBuilder private func sections(_ targets: MoveChoices) -> some View {
        rows(targets.places)
        if !targets.recent.isEmpty {
            heading(Text("最近使用"))
            rows(targets.recent)
        }
        if !targets.folders.isEmpty {
            heading(targets.owner.map { Text(plain: "\($0)的文件夹") } ?? Text("共有的文件夹"))
            rows(targets.folders)
        }
    }

    @ViewBuilder private func results(_ found: [MoveChoice]) -> some View {
        if found.isEmpty { BlankState(Text("没有匹配的文件夹"), isSmall: true) } else { rows(found) }
    }

    private func heading(_ title: Text) -> some View {
        title
            .font(13, .semibold)
            .foregroundStyle(.ink2)
            .lineLimit(1)
            .padding(.horizontal, 32)
            .padding(.bottom, 7)
            .accessibilityAddTraits(.isHeader)
    }

    private func rows(_ choices: [MoveChoice]) -> some View {
        Group {
            ForEach(choices) { choice in
                Button { choose(choice) } label: {
                    Cell(Text(verbatim: choice.name)) {
                        if let color = choice.color { FolderDot(color: color) } else { CellIcon(choice.icon) }
                    } trailing: {
                        CellValue(mark: choice.isHere ? .tick : .none)
                    }
                }
                .buttonStyle(.cell)
                .cardRow(isFirst: choice.id == choices.first?.id, isLast: choice.id == choices.last?.id)
                .accessibilityAddTraits(choice.isHere ? .isSelected : [])
            }
            Color.clear.frame(height: 22)
        }
    }

    private var searchField: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass").font(.system(size: 16, weight: .medium)).foregroundStyle(.ink3)
            TextField(text: $query, prompt: Text("查找文件夹").foregroundStyle(.ink3)) { Text("查找文件夹") }
                .font(17)
                .focused($isSearching)
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
                .submitLabel(.go)
                .onSubmit { if let first = targets?.matches(query).first { choose(first) } }
            if !query.isEmpty {
                Button { query = "" } label: { Image(systemName: "xmark.circle.fill").foregroundStyle(.ink4).frame(width: 30, height: 42) }
                    .accessibilityLabel("清除")
            }
        }
        .padding(.leading, 14)
        .padding(.trailing, 8)
        .frame(minHeight: 42)
        .background(.wash, in: .capsule)
        .padding(.horizontal, 16)
        .padding(.bottom, 14)
    }

    private func choose(_ choice: MoveChoice) {
        dismiss()
        if !choice.isHere { choice.move(threads) }
    }
}

/// A place in the list of the sheet.
struct MoveChoice: Identifiable {
    var id: String
    var name: String
    var icon = "folder"
    /// A folder's colour; the boxes have a symbol instead.
    var color: String?
    /// The folder of each mailbox the conversations come from.
    var folderIds: Set<String> = []
    /// They are all there already.
    var isHere = false
    var move: ([ThreadSummary]) -> Void
}

/// The places conversations can go, in the order the sheet lists them.
struct MoveChoices {
    var places: [MoveChoice]
    var recent: [MoveChoice] = []
    var folders: [MoveChoice]
    /// The mailbox of the folders, when it is one.
    var owner: String?

    /// Few folders are found at a glance.
    private static let few = 8
    private static let recentShown = 5

    var needsSearch: Bool { recent.count + folders.count > Self.few }

    init(_ threads: [ThreadSummary], app: AppModel) async {
        let mail = app.mail
        let options = MoveTargets.options(for: threads, folders: app.folders, accounts: app.accounts)
        let hidden = Set(app.folders.filter(\.isHidden).map(\.id))

        func place(_ role: FolderRole, isHere: Bool, move: @escaping ([ThreadSummary]) -> Void) -> MoveChoice {
            MoveChoice(id: role.rawValue, name: String(localized: role.name), icon: role.icon, isHere: isHere, move: move)
        }
        places = [
            place(.inbox, isHere: threads.allSatisfy(\.isInInbox)) {
                mail.move($0, to: MoveOption(id: "inbox", name: "", destination: .inbox))
            },
            place(.archive, isHere: threads.allSatisfy { $0.isArchived && !$0.isTrash && !$0.isSpam && $0.snoozeUntil == nil }) {
                mail.move($0, to: MoveOption(id: "archive", name: "", destination: .archive))
            },
            place(.spam, isHere: threads.allSatisfy(\.isSpam)) { mail.spam($0) },
            place(.trash, isHere: threads.allSatisfy(\.isTrash)) { mail.trash($0) },
        ]

        let accounts = Set(threads.map(\.accountId))
        owner = accounts.count == 1 ? app.account(accounts.first).map(app.name) : nil
        var movable: [MoveChoice] = options.compactMap { option in
            guard case .folder(let ids) = option.destination, !ids.values.allSatisfy(hidden.contains) else { return nil }
            return MoveChoice(id: option.id, name: option.name, color: option.color ?? "", folderIds: Set(ids.values)) { mail.move($0, to: option) }
        }
        // The folder they are in is listed too, so the user sees where they are.
        if let first = threads.first, threads.allSatisfy({ $0.folderId == first.folderId }), let here = app.folder(first.folderId),
           here.role == FolderRole.label.rawValue, !here.isHidden {
            let order = Dictionary(app.folders.enumerated().map { ("folder:" + $1.id, $0) }) { first, _ in first }
            movable.append(MoveChoice(id: "folder:" + here.id, name: here.name, color: here.color ?? "", isHere: true) { _ in })
            movable.sort { (order[$0.id] ?? 0) < (order[$1.id] ?? 0) }
        }
        folders = movable
        guard movable.count > Self.few else { return }
        var shown: Set<String> = []
        for id in await mail.recentTargets() where recent.count < Self.recentShown {
            guard let used = movable.first(where: { $0.folderIds.contains(id) }), shown.insert(used.id).inserted else { continue }
            recent.append(used)
        }
        folders = movable.filter { !shown.contains($0.id) }
    }

    /// Those whose name fits what was typed, the best first.
    func matches(_ query: String) -> [MoveChoice] {
        let wanted = query.trimmingCharacters(in: .whitespaces)
        return (recent + folders + places)
            .compactMap { choice in Self.score(choice.name, wanted).map { (choice, $0) } }
            .enumerated()
            .sorted { ($0.element.1, $0.offset) < ($1.element.1, $1.offset) }
            .map(\.element.0)
    }

    /// Lower is better: the start of the name, the start of a word in it, anywhere in it, its
    /// letters in this order; `nil` when it does not fit.
    static func score(_ name: String, _ query: String) -> Int? {
        let options: String.CompareOptions = [.caseInsensitive, .diacriticInsensitive, .widthInsensitive]
        if let range = name.range(of: query, options: options) {
            if range.lowerBound == name.startIndex { return 0 }
            return name[name.index(before: range.lowerBound)].isLetter ? 2 : 1
        }
        var rest = name.lowercased()[...]
        for letter in query.lowercased() {
            guard let at = rest.firstIndex(of: letter) else { return nil }
            rest = rest[rest.index(after: at)...]
        }
        return 3
    }
}
