import SwiftUI

/// One conversation in a list.
struct MailRow: View {
    let row: RowModel
    let page: ListPage
    let isCompact: Bool
    let previewLines: Int
    let isPicking: Bool

    /// A finger is on the sender's picture.
    @State private var isOnPicture = false
    @ScaledMetric private var unit: CGFloat = 1

    private var thread: ThreadSummary { row.thread }
    private var isCarried: Bool { MailDrag.shared.rows.contains(thread.id) }

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            if !isCompact { avatar }
            VStack(alignment: .leading, spacing: 0) {
                firstLine
                if isCompact { onlyLine } else { subject; preview; chips }
            }
        }
        .padding(.leading, Self.leading)
        .padding(.trailing, 18)
        .padding(.vertical, isCompact ? 10 : 12)
        .overlay(alignment: .topLeading) { dot }
        .opacity(isCarried ? 0.35 : 1)
        .animation(.easeOut(duration: 0.2), value: isCarried)
        .modifier(Reveal(store: page.store))
        .background { RowSurface(row: row, page: page, pictureEnd: isCompact ? 0 : Self.leading + 50, isOnPicture: $isOnPicture) }
        // While picking, a touch belongs to the list, which selects the row; unless it may drag it.
        .allowsHitTesting(!isPicking || page.canDrag)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(row.spoken)
        .accessibilityAddTraits(isPicking && page.picked.contains(thread.id) ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction { if isPicking { page.toggle(thread.id) } else { page.open(thread) } }
        .accessibilityActions {
            if case .code(let code)? = row.chips.first {
                Button("复制验证码") {
                    Clipboard.put(code)
                    page.codeCopied(thread)
                }
            }
            Button("选择") { page.pick(thread.id) }
        }
    }

    static let leading: CGFloat = 28

    /// Where the text of a row starts, and the line below it.
    static func inset(isCompact: Bool) -> CGFloat { isCompact ? leading : leading + 42 + 12 }

    // MARK: Parts

    private var avatar: some View {
        Avatar(name: row.person.displayName, email: row.person.email)
            .scaleEffect(isOnPicture ? 0.92 : 1)
            .animation(isOnPicture ? .easeOut(duration: 0.08) : Motion.standard, value: isOnPicture)
            .allowsHitTesting(false)
    }

    private var dot: some View {
        Circle()
            .fill(.brand)
            .frame(width: 9, height: 9)
            .scaleEffect(thread.isUnread ? 1 : 0.01)
            .opacity(thread.isUnread ? 1 : 0)
            .animation(.spring(response: 0.34, dampingFraction: 0.62), value: thread.isUnread)
            .padding(.leading, 10)
            .padding(.top, isCompact ? 10 + (21 * unit - 9) / 2 : 29)
            .allowsHitTesting(false)
    }

    private var firstLine: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text(verbatim: row.who).font(16.5, thread.isUnread ? .semibold : .medium).foregroundStyle(.ink)
            if let count = row.count {
                Text(count, format: .number).font(12, .semibold).monospacedDigit().foregroundStyle(.ink3).fixedSize()
            }
            marks
            Spacer(minLength: 6)
            Text(verbatim: row.time)
                .font(13.5, thread.isUnread ? .medium : .regular)
                .monospacedDigit()
                .foregroundStyle(thread.isUnread ? .brandText : .ink3)
                .fixedSize()
        }
        .lineLimit(1)
        .frame(height: 21 * unit)
        .padding(.bottom, 2)
        .allowsHitTesting(false)
    }

    @ViewBuilder private var marks: some View {
        if row.risk != nil || thread.isAnswered || thread.isStarred {
            HStack(spacing: 4) {
                if let risk = row.risk { Image(systemName: "exclamationmark.shield").foregroundStyle(risk) }
                if thread.isAnswered { Image(systemName: "arrowshape.turn.up.left").foregroundStyle(.ink3) }
                if thread.isStarred { Image(systemName: "star.fill").foregroundStyle(.amber) }
            }
            .font(13)
            .fixedSize()
        }
    }

    private var subject: some View {
        Text(verbatim: thread.title)
            .font(15, thread.isUnread ? .medium : .regular)
            .foregroundStyle(.ink)
            .lineLimit(1)
            .frame(height: 21 * unit)
            .allowsHitTesting(false)
    }

    @ViewBuilder private var preview: some View {
        if previewLines > 0, !thread.snippet.isEmpty {
            Text(verbatim: thread.snippet.orBlankDraft)
                .font(14.5)
                .foregroundStyle(.ink3)
                .lineLimit(previewLines)
                .lineHeight(.exact(points: 20 * unit))
                .allowsHitTesting(false)
        }
    }

    /// The compact row's subject and the words after it, on one line.
    private var onlyLine: some View {
        Text(Self.subjectAndPreview(thread))
            .font(14.5)
            .lineLimit(1)
            .frame(height: 20 * unit)
            .allowsHitTesting(false)
    }

    private static func subjectAndPreview(_ thread: ThreadSummary) -> AttributedString {
        var subject = AttributedString(thread.title)
        subject.foregroundColor = .ink
        var preview = AttributedString("  " + thread.snippet.orBlankDraft)
        preview.foregroundColor = .ink3
        return subject + preview
    }

    @ViewBuilder private var chips: some View {
        if !row.chips.isEmpty {
            Flow(spacing: 6) {
                ForEach(row.chips, id: \.self) { chip in
                    RowChipView(chip: chip) { page.codeCopied(thread) }
                }
            }
            .padding(.top, 7)
        }
    }
}

/// New contents rise into place after the filter or the category changed.
private struct Reveal: ViewModifier {
    let store: MailListStore
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func body(content: Content) -> some View {
        content.opacity(store.reveal).offset(y: reduceMotion ? 0 : 8 * (1 - store.reveal))
    }
}

private struct RowChipView: View {
    var chip: RowChip
    var onCopy: () -> Void

    var body: some View {
        switch chip {
        case .code(let code): CodeChip(code: code, onCopy: onCopy)
        case .sending: Chip(Text("等待投递"), icon: "paperplane", .tinted(.brand)).allowsHitTesting(false)
        case .failed: Chip(Text("投递失败，已存草稿"), icon: "exclamationmark.circle", .tinted(Color(hex: 0xdc2626))).allowsHitTesting(false)
        case .uncertain: Chip(Text("投递结果待确认"), icon: "questionmark.circle", .tinted(Color(hex: 0xd97706))).allowsHitTesting(false)
        case .wake(let time): Chip(Text(verbatim: time), icon: "clock", .tinted(Color(hex: 0xd97706))).allowsHitTesting(false)
        case .files: Chip(Text("附件"), icon: "paperclip").allowsHitTesting(false)
        case .file(let name): Chip(Text(verbatim: name), icon: "paperclip").allowsHitTesting(false)
        case .more(let count): Chip(Text("+\(count)")).allowsHitTesting(false)
        case .photos(let count): Chip(Text("\(count) 张照片"), icon: "photo").allowsHitTesting(false)
        case .label(let label): Chip(Text(verbatim: label.name), .tinted(Color(css: label.color) ?? .brand)).allowsHitTesting(false)
        }
    }
}

/// The heading of a day.
struct DayHeading: View {
    var title: String
    @ScaledMetric private var unit: CGFloat = 1
    private static let (above, below) = (CGFloat(14), CGFloat(5))

    /// `unit`: how large text is, compared with its usual size.
    static func height(_ unit: CGFloat) -> CGFloat { above + 18 * unit + below }

    var body: some View {
        Text(verbatim: title)
            .font(13, .semibold)
            .foregroundStyle(.ink2)
            .frame(maxWidth: .infinity, minHeight: 18 * unit, alignment: .leading)
            .padding(EdgeInsets(top: Self.above, leading: 20, bottom: Self.below, trailing: 20))
            .accessibilityAddTraits(.isHeader)
    }
}
