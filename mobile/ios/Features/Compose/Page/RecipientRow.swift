import SwiftUI

/// A line of the message's head: what it is, what is in it, and a hairline below.
struct FieldRow<Content: View>: View {
    var label: Text?
    @ViewBuilder var content: Content

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            label?.font(16.5).foregroundStyle(.ink3).fixedSize()
            content
        }
        .padding(.vertical, 11)
        .frame(maxWidth: .infinity, minHeight: 47, alignment: .leading)
        .overlay(alignment: .bottom) { Color.hairline.frame(height: 0.5) }
        .contentShape(.rect)
        .padding(.horizontal, 20)
    }
}

/// The people a message goes to, and the field to add more.
struct RecipientRow: View {
    var model: ComposeModel
    var lookup: RecipientLookup
    var field: ComposeModel.Field
    /// Where the row ends, for the suggestions below it.
    var onBottom: (CGFloat) -> Void
    var onPickContacts: (() -> Void)?

    var body: some View {
        FieldRow(label: Text(name)) {
            TokenFlow(fieldWidth: model.focus == field || !model.typed(in: field).isEmpty ? 64 : 20) {
                ForEach(model[field]) { person in
                    RecipientToken(person: person, correct: { correct(person) }) {
                        withAnimation(Motion.quick) { model.remove(person, from: field) }
                    }
                    .transition(.scale(scale: 0.8).combined(with: .opacity))
                }
                input
            }
            if let onPickContacts {
                Button(action: onPickContacts) {
                    Image(systemName: "person.badge.plus").font(.system(size: 20)).foregroundStyle(.brand).contentShape(.rect.inset(by: -12))
                }
                .buttonStyle(.plain)
                .accessibilityLabel("从通讯录选")
            }
        }
        .onTapGesture { model.setFocus(field) }
        .onGeometryChange(for: CGFloat.self) { $0.frame(in: .named(ComposePage.space)).maxY } action: { onBottom($0) }
        .onChange(of: model.focus) { old, new in if old == field, new != field { lookup.didLeave(field) } }
    }

    private var name: LocalizedStringResource {
        switch field {
        case .cc: "抄送"
        case .bcc: "密送"
        default: "收件人"
        }
    }

    private var input: some View {
        ComposeField(
            model: model, field: field, text: Binding { model.typed(in: field) } set: { model.setTyped($0, in: field) },
            label: String(localized: name),
            onChange: { lookup.didType($0, in: field, isChoosing: $1) },
            onReturn: { lookup.didReturn(in: field) },
            onDeleteInEmpty: { if let last = model[field].last { withAnimation(Motion.quick) { model.remove(last, from: field) } } },
            onPaste: { lookup.paste($0, in: field) })
    }

    /// Puts the address back into the field, to be finished.
    private func correct(_ person: Recipient) {
        withAnimation(Motion.quick) { model.remove(person, from: field) }
        model.setTyped(person.email, in: field)
        model.setFocus(field)
    }
}

/// One person the message goes to.
struct RecipientToken: View {
    var person: Recipient
    var correct: () -> Void
    var remove: () -> Void

    var body: some View {
        let isBad = !person.isSendable
        Menu {
            Section(person.email) {
                if isBad {
                    Button(person.lacksEnding ? "地址少了后缀，点这里修改" : "地址不完整，点这里修改", systemImage: "pencil", action: correct)
                } else {
                    Button("拷贝地址", systemImage: "doc.on.doc") {
                        UIPasteboard.general.string = person.email
                        Haptic.success()
                    }
                }
                Button("移除", systemImage: "xmark", role: .destructive, action: remove)
            }
        } label: {
            HStack(spacing: 6) {
                if isBad {
                    Image(systemName: "exclamationmark.circle").font(.system(size: 16, weight: .medium))
                } else {
                    Avatar(name: person.name, email: person.email, size: 22)
                }
                Text(verbatim: person.title).font(15, .medium).lineLimit(1).truncationMode(.middle)
            }
            .foregroundStyle(isBad ? Color.danger : .brandText)
            .padding(.leading, isBad ? 9 : 4)
            .padding(.trailing, 11)
            .frame(minHeight: 30)
            .background(isBad ? Color.dangerSoft : .brandSoft, in: .capsule)
        }
        .menuOrder(.fixed)
        .tint(.ink)
        .accessibilityLabel(Text(verbatim: person.name.isEmpty ? person.email : "\(person.name), \(person.email)"))
        .accessibilityValue(isBad ? Text("地址不完整") : Text(verbatim: ""))
    }
}

/// Tokens in rows, and the field in what is left of the last one.
struct TokenFlow: Layout {
    var spacing: CGFloat = 6
    /// What the field needs at least, or it goes to a row of its own.
    var fieldWidth: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.replacingUnspecifiedDimensions().width
        return CGSize(width: width, height: frames(subviews, width).map(\.maxY).max() ?? 0)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for (subview, frame) in zip(subviews, frames(subviews, bounds.width)) {
            subview.place(at: CGPoint(x: bounds.minX + frame.minX, y: bounds.minY + frame.minY), proposal: ProposedViewSize(frame.size))
        }
    }

    func explicitAlignment(of guide: VerticalAlignment, in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGFloat? {
        guard guide == .firstTextBaseline, let field = subviews.last else { return nil }
        let frame = frames(subviews, bounds.width).last ?? .zero
        let size = ProposedViewSize(frame.size)
        // The rows are as far apart as the field is high; the label stands by the first one.
        return bounds.minY + (subviews.count > 1 ? 0 : frame.minY) + field.dimensions(in: size).height * 0.75
    }

    /// The tokens are a little higher than the line they stand in, so that a row with one is no
    /// higher than an empty one.
    private func frames(_ subviews: Subviews, _ width: CGFloat) -> [CGRect] {
        guard let field = subviews.last else { return [] }
        let line = field.sizeThatFits(ProposedViewSize(width: width, height: nil)).height
        var frames: [CGRect] = []
        var x: CGFloat = 0, y: CGFloat = 0, step = line
        for token in subviews.dropLast() {
            let size = token.sizeThatFits(ProposedViewSize(width: width, height: nil))
            step = max(step, size.height + spacing)
            if x > 0, x + size.width > width { (x, y) = (0, y + step) }
            frames.append(CGRect(x: x, y: y + (line - size.height) / 2, width: min(size.width, width), height: size.height))
            x += size.width + spacing
        }
        if x > 0, x + fieldWidth > width { (x, y) = (0, y + step) }
        frames.append(CGRect(x: x, y: y, width: width - x, height: line))
        return frames
    }
}
