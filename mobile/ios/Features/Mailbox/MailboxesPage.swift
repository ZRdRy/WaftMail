import SwiftUI

/// The first page: which mailbox is on show, its boxes, and the user's own folders.
struct MailboxesPage: View {
    @Environment(AppModel.self) private var app
    @Environment(\.barEdge) private var barEdge
    @State private var scroll = ListScroll()

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                Text("邮箱")
                    .font(34, .bold)
                    .kerning(-0.2)
                    .frame(minHeight: 42)
                    .padding(.top, 2)
                    .padding(.horizontal, 20)
                    .accessibilityAddTraits(.isHeader)
                AccountStrip()
                BoxTiles()
                CellGroup {
                    ForEach([FolderRole.drafts, .sent, .archive, .spam, .trash], id: \.self) { BoxCell(role: $0) }
                }
                ForEach(app.accounts.filter { app.scope == nil || $0.id == app.scope }) { FolderRows(account: $0) }
                PageTail()
            }
            .padding(.bottom, 24)
        }
        .scrollIndicators(.hidden)
        .onScrollGeometryChange(for: CGFloat.self) { $0.contentOffset.y + $0.contentInsets.top } action: { scroll.moved(to: $1) }
        .background {
            ZStack {
                Color.group.ignoresSafeArea()
                BoxesSky(scroll: scroll)
            }
        }
        // As a column of its own it stands beside a list that has them.
        .safeAreaBar(edge: .bottom, spacing: 0) { if !app.router.hasSidebar { BottomBar { EmptyView() }.atBottomEdge() } }
        .toolbarTitleDisplayMode(.inline)
        .toolbar {
            if barEdge == nil { ToolbarItem(placement: .principal) { BoxesTitle(scroll: scroll) } }
            ToolbarItem(placement: .topBarTrailing) {
                Button("设置", systemImage: "gearshape", action: app.router.openSettings).tint(.ink)
            }
            if barEdge != nil { SideTools {} }
        }
    }
}

private struct BoxesSky: View {
    let scroll: ListScroll

    var body: some View { Sky(height: 276, scrolled: scroll.offset + 92) }
}

private struct BoxesTitle: View {
    let scroll: ListScroll

    var body: some View { BarTitle(Text("邮箱"), isShown: scroll.isPastTitle) }
}

// MARK: - Boxes

/// The four places looked at most, with how much is in each.
private struct BoxTiles: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        Grid(horizontalSpacing: 12, verticalSpacing: 12) {
            GridRow {
                tile("收件箱", icon: "tray", color: Color(hex: 0x2563eb), count: app.unread(in: app.scope), route: .list(.inbox))
                tile(Words.starred, icon: "star.fill", color: Color(hex: 0xe09b0b), count: total(.starred), route: .list(MailList(role: .starred)))
            }
            GridRow {
                tile("稍后", icon: "clock", color: Color(hex: 0x7c5ce0), count: total(.snoozed), route: .list(MailList(role: .snoozed)))
                tile("待办", icon: "checklist", color: Color(hex: 0x16a34a), count: app.openTodos, route: .todos)
            }
        }
        .padding(.top, 12)
        .padding(.horizontal, 16)
        .padding(.bottom, 22)
    }

    private func total(_ role: FolderRole) -> Int { ListCount(app: app, list: MailList(role: role)).total }

    private func tile(_ title: LocalizedStringResource, icon: String, color: Color, count: Int, route: Route) -> some View {
        Button { app.router.path = [route] } label: {
            VStack(alignment: .leading, spacing: 0) {
                HStack(alignment: .top) {
                    Image(systemName: icon)
                        .font(.system(size: 17, weight: .medium))
                        .foregroundStyle(.white)
                        .frame(width: 36, height: 36)
                        .background(color, in: .circle)
                    Spacer(minLength: 0)
                    if count > 0 { Text(count, format: .number).font(27, .bold, design: .rounded).foregroundStyle(.ink).frame(minHeight: 34) }
                }
                Spacer(minLength: 6)
                Text(title).font(16, .semibold).foregroundStyle(.ink2)
            }
            .padding(.horizontal, 15)
            .padding(.vertical, 13)
            .frame(maxWidth: .infinity, minHeight: 94)
        }
        .buttonStyle(TileStyle())
        .overlay { RoundedRectangle(cornerRadius: 24, style: .continuous).strokeBorder(Color.brand, lineWidth: 2.5).opacity(app.router.isOnShow(route) ? 1 : 0) }
        .takesMail(BoxPlace(route), cornerRadius: 24, inset: 0)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(app.router.isOnShow(route) ? .isSelected : [])
    }
}

private struct TileStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background {
                RoundedRectangle(cornerRadius: 24, style: .continuous).fill(.card)
                    .overlay { RoundedRectangle(cornerRadius: 24, style: .continuous).fill(Color.ink.opacity(configuration.isPressed ? 0.05 : 0)) }
            }
            .contentShape(.rect)
            .contentShape(.hoverEffect, .rect(cornerRadius: 24, style: .continuous))
            .hoverEffect(.highlight)
            .scaleEffect(configuration.isPressed ? 0.965 : 1)
            .animation(configuration.isPressed ? .easeOut(duration: 0.08) : Motion.standard, value: configuration.isPressed)
    }
}

private struct BoxCell: View {
    let role: FolderRole
    @Environment(AppModel.self) private var app

    var body: some View {
        Button { app.router.path = [.list(MailList(role: role))] } label: {
            Cell(Text(role.name)) { CellIcon(role.icon) } trailing: { CellValue(count > 0 ? Text(count, format: .number) : nil) }
        }
        .buttonStyle(.cell)
        .marked(app.router.isOnShow(.list(MailList(role: role))))
        .takesMail(.box(role))
        .containerValue(\.cellInset, 58)
    }

    /// Drafts wait to be written, and new mail in spam may be there by mistake; the rest needs no number.
    private var count: Int {
        let count = ListCount(app: app, list: MailList(role: role))
        return switch role {
        case .drafts: count.total
        case .spam: count.unread
        default: 0
        }
    }
}

extension Router {
    /// It is the list in the column beside the mailboxes.
    func isOnShow(_ list: Route) -> Bool { hasSidebar && lists.first == list && !lists.contains(.settings(.root)) }
}

/// How fresh the mail is, and which mailbox needs help.
private struct PageTail: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        TimelineView(.everyMinute) { text(at: $0.date).balanced() }
            .font(13)
            .foregroundStyle(.ink3)
            .frame(maxWidth: .infinity)
            .padding(.horizontal, 20)
            .padding(.bottom, 8)
    }

    private func text(at now: Date) -> Text {
        let state = app.isOffline ? Text("没有网络，显示的是本机邮件") : SyncState(app: app, now: now).text
        guard let account = app.accounts.first(where: app.isLockedOut) else { return state }
        let name = app.name(of: account)
        let help = account.authMethod == .oauth ? Text(plain: "\(name)需要重新登录") : Text(plain: "\(name)需要更新密码")
        return Text("\(state) · \(help)")
    }
}
