import SwiftUI

/// What looks like a slip, all on one sheet, with a way to put each right.
struct SendCheckSheet: View {
    var model: ComposeModel
    var doubts: ComposeModel.Doubts

    /// More people than this are only counted.
    private static let shown = 5

    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(Text("发送前看一眼"), onClose: { model.doubts = nil })
            VStack(spacing: 0) { ForEach(doubts.warnings, id: \.self, content: row) }.padding(.horizontal, 22).padding(.bottom, 4)
            recipients
            SheetFooter {
                Button("仍然发送") { act { Task { await model.deliver() } } }.buttonStyle(.wide())
            }
        }
        .fittedSheet()
    }

    /// Closes the sheet first: what follows happens on the page.
    private func act(_ action: @escaping () -> Void) {
        model.doubts = nil
        Task {
            try? await Task.sleep(for: .milliseconds(120))
            action()
        }
    }

    // MARK: Warnings

    @ViewBuilder private func row(_ warning: SendWarning) -> some View {
        switch warning {
        case .replyNotice(let notice):
            row("arrowshape.turn.up.left", Text(verbatim: notice))
        case .accountChanged(let from, let to):
            row("at", Text("换了发件账号"), Text(plain: "对方原来写给 \(from)，现在用 \(to) 回复"))
        case .lookalike(let written, let known):
            row(
                "exclamationmark.shield", Text("地址和联系人很像，但不一样"),
                Text(plain: known.name.isEmpty
                    ? "你写的是 \(written)，以前往来的是 \(known.email)" : "你写的是 \(written)，通讯录里\(known.name)是 \(known.email)"),
                fix: ("改成通讯录的", { model.replace(Recipient(email: written), with: known) }))
        case .missingAttachment:
            row("paperclip", Text("提到了附件，但还没有添加"), fix: ("去添加", { model.keyboard.open(.attachments) }))
        case .emptySubject:
            row("pencil.line", Text("主题是空的"), fix: ("填写主题", { model.setFocus(.subject) }))
        }
    }

    private func row(
        _ icon: String, _ title: Text, _ detail: Text? = nil, fix: (name: LocalizedStringKey, run: () -> Void)? = nil
    ) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 13) {
            Image(systemName: icon).font(.system(size: 19, weight: .medium)).foregroundStyle(.amber).frame(width: 24).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 0) {
                title.font(16, .semibold)
                detail?.font(14).lineSpacing(2).foregroundStyle(.ink2)
                if let fix {
                    Button(fix.name) { act(fix.run) }
                        .font(15)
                        .foregroundStyle(.brandText)
                        .buttonStyle(.pressable)
                        .padding(.top, 6)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.vertical, 11)
        .overlay(alignment: .bottom) { Color.hairline.frame(height: 0.5) }
    }

    // MARK: Who gets it

    private var recipients: some View {
        let everyone = model.everyone
        return VStack(alignment: .leading, spacing: 8) {
            Text("会发给").font(13).foregroundStyle(.ink3)
            ForEach(everyone.prefix(Self.shown)) { person in
                HStack(spacing: 8) {
                    Avatar(name: person.name, email: person.email, size: 24)
                    if !person.name.isEmpty { Text(verbatim: person.name).font(15, .semibold).lineLimit(1).layoutPriority(1) }
                    Text(verbatim: person.email).font(15).foregroundStyle(.ink2).lineLimit(1).truncationMode(.middle)
                }
                .accessibilityElement(children: .combine)
            }
            if everyone.count > Self.shown { Text("还有 \(everyone.count - Self.shown) 位").font(14).foregroundStyle(.ink3) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(EdgeInsets(top: 12, leading: 22, bottom: 10, trailing: 22))
    }
}
