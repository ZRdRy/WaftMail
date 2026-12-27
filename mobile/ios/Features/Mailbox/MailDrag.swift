import SwiftUI
import UniformTypeIdentifiers

/// A place among the mailboxes that mail can be dragged to.
nonisolated enum BoxPlace: Hashable, Sendable {
    case box(FolderRole)
    case folder(Folder)

    /// The box a page shows.
    init?(_ route: Route) {
        guard case .list(let list) = route, list.folderId == nil else { return nil }
        self = .box(list.role)
    }
}

extension ListPage {
    /// Rows can be dragged where the mailboxes stand beside them.
    var canDrag: Bool { app.router.hasSidebar && role != .drafts }

    /// What goes along when a row is dragged: with a picked one, everything that is picked.
    func dragged(with thread: ThreadSummary) -> [ThreadSummary] {
        isPicking && picked.contains(thread.id) ? store.threads(picked) : [thread]
    }

    /// Those of the conversations that can go to a place: not what is there already, nor what the
    /// buttons and menus of this list would not move there. A folder takes all of them or none.
    func movable(_ threads: [ThreadSummary], to place: BoxPlace) -> [ThreadSummary] {
        switch place {
        case .box(.inbox): threads.filter(canPutBack)
        case .box(.archive): threads.filter { canArchive($0) || $0.isSpam || $0.isTrash }
        case .box(.spam): threads.filter { canReport($0) && !$0.isSpam }
        case .box(.trash): threads.filter { !$0.isTrash }
        case .box(.starred): threads.filter { !$0.isStarred }
        case .box: []
        case .folder(let folder): option(for: threads, in: folder) == nil ? [] : threads
        }
    }

    func move(_ threads: [ThreadSummary], to place: BoxPlace) {
        let going = movable(threads, to: place)
        switch place {
        case .box(.inbox): putBack(going)
        case .box(.archive): archive(going)
        case .box(.spam): spam(going)
        case .box(.trash): trash(going)
        case .box(.starred): star(going, true)
        case .box: break
        case .folder(let folder): if let option = option(for: going, in: folder) { app.mail.move(going, to: option) }
        }
    }

    /// Mail of several mailboxes goes to the folder of that name in each of them, if all have one.
    private func option(for threads: [ThreadSummary], in folder: Folder) -> MoveOption? {
        MoveTargets.options(for: threads, folders: app.folders, accounts: app.accounts).first {
            if case .folder(let ids) = $0.destination { ids.values.contains(folder.id) } else { false }
        }
    }
}

// MARK: - On its way

/// The mail that is being dragged. It stays in the app, so the places need not read it from the
/// items that are dropped.
@Observable final class MailDrag {
    static let shared = MailDrag()

    /// The rows it was taken from, which are pale meanwhile.
    private(set) var rows: Set<String> = []
    @ObservationIgnored private var threads: [ThreadSummary] = []
    @ObservationIgnored private weak var page: ListPage?

    func begin(_ threads: [ThreadSummary], from page: ListPage) {
        (self.threads, self.page) = (threads, page)
        rows = Set(threads.map(\.id))
    }

    /// The finger let go, or the drag was called off.
    func end() {
        // Where it landed, `land` sees to the rows.
        if !threads.isEmpty { rows = [] }
        (threads, page) = ([], nil)
    }

    func canLand(on place: BoxPlace) -> Bool { page?.movable(threads, to: place).isEmpty == false }

    func land(on place: BoxPlace) -> Bool {
        guard let page, canLand(on: place) else { return false }
        if page.isPicking, threads.allSatisfy({ page.picked.contains($0.id) }) { page.stopPicking() }
        page.move(threads, to: place)
        (threads, self.page) = ([], nil)
        // Rows that leave the list stay pale until they are out.
        Task {
            try? await Task.sleep(for: .seconds(0.8))
            if threads.isEmpty { rows = [] }
        }
        return true
    }

    /// One for each conversation: the system says how many there are.
    static func item(for thread: ThreadSummary) -> UIDragItem {
        let provider = NSItemProvider()
        provider.registerDataRepresentation(forTypeIdentifier: UTType.conversation.identifier, visibility: .ownProcess) { done in
            done(Data(), nil)
            return nil
        }
        let item = UIDragItem(itemProvider: provider)
        item.localObject = thread.id
        return item
    }
}

nonisolated extension UTType {
    /// A conversation of this app, which means nothing to any other.
    static let conversation = UTType(exportedAs: "app.waftmail.ios.conversation")
}

/// A conversation on its way, small enough not to hide where it goes.
struct DragCard: View {
    let row: RowModel

    var body: some View {
        HStack(spacing: 9) {
            Avatar(name: row.person.displayName, email: row.person.email, size: 30)
            VStack(alignment: .leading, spacing: 1) {
                Text(verbatim: row.who).font(14, .semibold).foregroundStyle(.ink)
                Text(verbatim: row.thread.title).font(12.5).foregroundStyle(.ink2)
            }
            .lineLimit(1)
        }
        .padding(.leading, 9)
        .padding(.trailing, 14)
        .frame(maxWidth: 230, minHeight: 46, alignment: .leading)
        .background(.raised)
    }

    static func picture(of row: RowModel, in traits: UITraitCollection) -> UIDragPreview? {
        let drawing = ImageRenderer(content: DragCard(row: row).environment(\.colorScheme, traits.userInterfaceStyle == .dark ? .dark : .light))
        drawing.scale = traits.displayScale
        guard let image = drawing.uiImage else { return nil }
        let look = UIDragPreviewParameters()
        look.visiblePath = UIBezierPath(roundedRect: CGRect(origin: .zero, size: image.size), cornerRadius: 14)
        return UIDragPreview(view: UIImageView(image: image), parameters: look)
    }
}

// MARK: - Where it lands

extension View {
    /// Lights up under dragged mail that can go to this place, and takes it.
    func takesMail(_ place: BoxPlace?, cornerRadius: CGFloat = 16, inset: CGFloat = 4) -> some View {
        modifier(Landing(place: place, cornerRadius: cornerRadius, inset: inset))
    }
}

private struct Landing: ViewModifier {
    var place: BoxPlace?
    var cornerRadius: CGFloat
    var inset: CGFloat
    @State private var isOver = false

    func body(content: Content) -> some View {
        content
            .overlay {
                let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                shape.fill(Color.brand.opacity(0.18)).overlay { shape.strokeBorder(Color.brand, lineWidth: 2.5) }
                    .padding(inset)
                    .opacity(isOver ? 1 : 0)
                    .allowsHitTesting(false)
            }
            .onDrop(of: [.conversation], delegate: Drop(place: place, isOver: $isOver))
    }

    private struct Drop: DropDelegate {
        var place: BoxPlace?
        @Binding var isOver: Bool

        func validateDrop(info: DropInfo) -> Bool { place.map(MailDrag.shared.canLand) ?? false }

        func dropEntered(info: DropInfo) {
            Haptic.tick()
            withAnimation(.easeOut(duration: 0.12)) { isOver = true }
        }

        func dropUpdated(info: DropInfo) -> DropProposal? { DropProposal(operation: .move) }

        func dropExited(info: DropInfo) { withAnimation(.easeOut(duration: 0.2)) { isOver = false } }

        func performDrop(info: DropInfo) -> Bool {
            withAnimation(.easeOut(duration: 0.35)) { isOver = false }
            return place.map(MailDrag.shared.land) ?? false
        }
    }
}
