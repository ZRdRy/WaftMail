import SwiftUI

/// What the page offers before anything is typed.
struct SearchStart: View {
    @Environment(AppModel.self) private var app
    var model: SearchModel

    var body: some View {
        SearchHeading("快速筛选", isFirst: true)
        chips
        if !model.frequent.isEmpty {
            SearchHeading("常联系的人")
            people
        }
        if !app.prefs.recentSearches.isEmpty {
            SearchHeading("最近搜索") {
                Button { withAnimation(Motion.standard) { app.prefs.recentSearches = [] } } label: {
                    Text("清除").font(13, .medium).foregroundStyle(.brandText).contentShape(.rect.inset(by: -24))
                }
                .buttonStyle(.pressable)
            }
            ForEach(app.prefs.recentSearches, id: \.self) { recent(_: $0) }
        }
    }

    private var chips: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 8) {
                ForEach(SearchFilter.allCases) { filter in
                    Button { model.filters.append(filter) } label: {
                        HStack(spacing: 7) {
                            Image(systemName: filter.icon).font(.system(size: 14.5, weight: .medium)).foregroundStyle(.brand).frame(width: 18)
                            Text(filter.name).font(15.5, .medium)
                        }
                        .padding(.leading, 12)
                        .padding(.trailing, 14)
                        .frame(minHeight: 40)
                        .background(.wash, in: .capsule)
                    }
                    .buttonStyle(.pressable)
                }
            }
            .padding(.horizontal, 20)
        }
        .scrollIndicators(.hidden)
        .fadesAtBars()
    }

    private var people: some View {
        ScrollView(.horizontal) {
            HStack(alignment: .top, spacing: 6) {
                ForEach(model.frequent, id: \.email) { person in
                    let who = Participant(name: person.name, email: person.email)
                    Button { model.text = who.displayName } label: {
                        VStack(spacing: 6) {
                            Avatar(name: person.name, email: person.email, size: 52)
                            Text(verbatim: who.displayName.split(separator: " ").first.map(String.init) ?? "")
                                .font(13)
                                .foregroundStyle(.ink2)
                                .lineLimit(1)
                        }
                        .frame(width: 68)
                    }
                    .buttonStyle(.pressable)
                    .accessibilityLabel(Text(verbatim: who.displayName))
                }
            }
            .padding(.horizontal, 14)
        }
        .scrollIndicators(.hidden)
        .fadesAtBars()
    }

    private func recent(_ words: String) -> some View {
        Button { model.text = words } label: {
            ResultCell(isFirst: words == app.prefs.recentSearches.first) {
                CellIcon("clock.arrow.circlepath", .ink3)
            } text: {
                Text(verbatim: words).font(17).lineLimit(1)
            }
        }
        .buttonStyle(.cell)
        .swipeActions {
            Button("移除", systemImage: "trash", role: .destructive) { remove(words) }.labelStyle(.iconOnly).tint(SwipeAction.trash.tint)
        }
        .contextMenu {
            Button("移除", systemImage: "trash", role: .destructive) { withAnimation(Motion.standard) { remove(words) } }
        }
    }

    private func remove(_ words: String) { app.prefs.recentSearches.removeAll { $0 == words } }
}

/// The answer to a search, section by section.
struct SearchResults: View {
    static let top = "top"

    var model: SearchModel
    var answer: SearchAnswer
    var onRun: (SearchCommand) -> Void
    var onOpen: (MailHit) -> Void
    var onOpenFile: (FoundAttachment) -> Void

    private var words: [String] { answer.question.words }

    var body: some View {
        Color.clear.frame(height: 0).background { ScrollFinder(model.place) }.id(Self.top).accessibilityHidden(true)
        if !answer.commands.isEmpty {
            SearchHeading("去这里", isFirst: true)
            ForEach(answer.commands) { command in
                Button { onRun(command) } label: {
                    ResultCell(isFirst: command.id == answer.commands.first?.id) {
                        CellIcon(command.icon)
                    } text: {
                        MarkedText(command.title, marking: words).font(17).lineLimit(1)
                    } trailing: {
                        Image(systemName: "arrow.up.right").font(.system(size: 14, weight: .semibold)).foregroundStyle(.ink4).accessibilityHidden(true)
                    }
                }
                .buttonStyle(.cell)
            }
        }
        if !answer.people.isEmpty {
            SearchHeading("联系人", isFirst: answer.commands.isEmpty)
            ForEach(answer.people, id: \.email) { person in
                Button { model.text = person.email } label: {
                    ResultCell(isFirst: person.email == answer.people.first?.email) {
                        Avatar(name: person.name, email: person.email, size: 32)
                    } text: {
                        MarkedText(person.name.isEmpty ? person.email : person.name, marking: words).font(17).lineLimit(1)
                        if !person.name.isEmpty {
                            MarkedText(person.email, marking: words).font(13).foregroundStyle(.ink3).lineLimit(1)
                        }
                    }
                }
                .buttonStyle(.cell)
                .accessibilityHint("找和这个人有关的邮件")
            }
        }
        if !answer.files.isEmpty {
            SearchHeading("附件", isFirst: answer.commands.isEmpty && answer.people.isEmpty)
            ForEach(answer.files) { file in
                Button { onOpenFile(file) } label: {
                    ResultCell(isFirst: file.id == answer.files.first?.id) {
                        FileTile(file: file)
                    } text: {
                        MarkedText(file.filename, marking: words).font(17).lineLimit(1).truncationMode(.middle)
                        Text(plain: "\(Participant(name: file.fromName, email: file.fromEmail).displayName) · \(DateText.short(Date(ms: file.date)))")
                            .font(13).foregroundStyle(.ink3).lineLimit(1)
                    }
                }
                .buttonStyle(.cell)
            }
        }
        SearchHeading(
            answer.isCut ? "邮件 · \(answer.mail.count)+ 封" : "邮件 · \(answer.mail.count) 封",
            isFirst: answer.commands.isEmpty && answer.people.isEmpty && answer.files.isEmpty
        )
        ForEach(answer.mail) { hit in
            Button { onOpen(hit) } label: { MailHitRow(hit: hit, words: words, isFirst: hit.id == answer.mail.first?.id) }
                .buttonStyle(.cell)
        }
        if answer.mail.isEmpty { NothingFound(model: model) }
    }
}

private struct NothingFound: View {
    var model: SearchModel

    var body: some View {
        VStack(spacing: 0) {
            BlankState(Text("没有找到相关邮件"), detail: Text("换个词，或者看看是不是选对了邮箱"), isSmall: true)
            if model.scope != nil {
                Button("在全部邮箱里找") { model.scope = nil }.buttonStyle(.wide(.plain)).padding(.top, -18)
            }
        }
    }
}

/// Something could not be read: why, and another try.
struct FailedLoad: View {
    var title: LocalizedStringKey
    var reason: String
    var onRetry: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            BlankState(Text(title), detail: Text(verbatim: reason), isSmall: true)
            Button("重试", action: onRetry).buttonStyle(.wide(.plain)).padding(.top, -18)
        }
    }
}

// MARK: Parts

private struct SearchHeading<Accessory: View>: View {
    var title: LocalizedStringKey
    /// The first one has nothing above to keep away from.
    var isFirst: Bool
    var accessory: Accessory

    init(_ title: LocalizedStringKey, isFirst: Bool = false, @ViewBuilder accessory: () -> Accessory) {
        self.title = title
        self.isFirst = isFirst
        self.accessory = accessory()
    }

    var body: some View {
        HStack(spacing: 0) {
            Text(title).font(13, .semibold).foregroundStyle(.ink2).accessibilityAddTraits(.isHeader)
            Spacer(minLength: 8)
            accessory
        }
        .padding(.horizontal, 20)
        .padding(.top, isFirst ? 10 : 24)
        .padding(.bottom, 8)
    }
}

private extension SearchHeading where Accessory == EmptyView {
    init(_ title: LocalizedStringKey, isFirst: Bool = false) { self.init(title, isFirst: isFirst) { EmptyView() } }
}

/// A row with something small at its front: a page, a person, a file, an earlier search.
private struct ResultCell<Icon: View, Label: View, Trailing: View>: View {
    var isFirst: Bool
    @ViewBuilder var icon: Icon
    @ViewBuilder var text: Label
    @ViewBuilder var trailing: Trailing

    var body: some View {
        HStack(spacing: 12) {
            icon.frame(width: 30)
            VStack(alignment: .leading, spacing: 1) { text }
            Spacer(minLength: 0)
            trailing
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 9)
        .frame(minHeight: 54)
        .contentShape(.rect)
        .overlay(alignment: .top) { if !isFirst { Color.hairline.frame(height: 0.5).padding(.leading, 62) } }
    }
}

private extension ResultCell where Trailing == EmptyView {
    init(isFirst: Bool, @ViewBuilder icon: () -> Icon, @ViewBuilder text: () -> Label) {
        self.init(isFirst: isFirst, icon: icon, text: text) { EmptyView() }
    }
}

private struct MailHitRow: View {
    var hit: MailHit
    var words: [String]
    var isFirst: Bool

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            Avatar(name: hit.sender.name, email: hit.sender.email)
            VStack(alignment: .leading, spacing: 4) {
                HStack(alignment: .firstTextBaseline, spacing: 12) {
                    MarkedText(hit.sender.displayName, marking: words).font(16.5, .medium).lineLimit(1)
                    Spacer(minLength: 0)
                    Text(verbatim: DateText.short(hit.date)).font(13.5).foregroundStyle(.ink3).lineLimit(1).fixedSize()
                }
                MarkedText(hit.subject.orNoSubject, marking: words).font(15).lineLimit(1)
                MarkedText(hit.snippet).font(14.5).foregroundStyle(.ink3).lineLimit(1)
                if let place = hit.place {
                    Text(verbatim: place)
                        .font(12, .medium)
                        .foregroundStyle(.ink2)
                        .lineLimit(1)
                        .padding(.horizontal, 7)
                        .frame(minHeight: 20)
                        .background(.wash, in: .rect(cornerRadius: 6, style: .continuous))
                        .padding(.top, 3)
                }
            }
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 11)
        .contentShape(.rect)
        .overlay(alignment: .top) { if !isFirst { Color.hairline.frame(height: 0.5).padding(.leading, 74) } }
    }
}

/// The kind of a file, as a small coloured sheet of paper.
private struct FileTile: View {
    var file: FoundAttachment

    var body: some View {
        let icon = fileIcon(filename: file.filename, mimeType: file.mimeType)
        Image(systemName: icon)
            .font(.system(size: 16, weight: .medium))
            .foregroundStyle(.white)
            .frame(width: 32, height: 38)
            .background(color(of: icon), in: .rect(cornerRadius: 8, style: .continuous))
            .accessibilityHidden(true)
    }

    private func color(of icon: String) -> Color {
        if file.mimeType == "application/pdf" || file.filename.lowercased().hasSuffix(".pdf") { return Color(hex: 0xe5484d) }
        return switch icon {
        case "tablecells": Color(hex: 0x1f9d57)
        case "photo": Color(hex: 0x2f9fe0)
        default: Color(hex: 0x7d8797)
        }
    }
}
