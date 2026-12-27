import SwiftUI

/// The head of the message: who it goes to and comes from, and what it is about.
struct ComposeFields: View {
    var model: ComposeModel
    /// Where a field for people ends.
    var onBottom: (ComposeModel.Field, CGFloat) -> Void
    @Environment(AppModel.self) private var app

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let failure = model.failure { FailureNote(failure: failure).padding(.top, 4).padding(.bottom, 10) }
            people(.to) { model.extra = .contacts }.modifier(Shake(count: model.shakes))
            if let notice = model.notice, model.kind == .reply {
                Notice(icon: "arrowshape.turn.up.left", text: Text(verbatim: notice), isWarning: true).padding(.vertical, 10)
            }
            if showsFavourites {
                FavouritesStrip(people: model.lookup.favourites, pick: pick).transition(.opacity.animation(.easeOut(duration: 0.2)))
            }
            if model.showsAllFields {
                people(.cc)
                people(.bcc)
                sender
            } else {
                summary
            }
            subject
        }
        .animation(Motion.standard, value: showsFavourites)
    }

    private func people(_ field: ComposeModel.Field, pick: (() -> Void)? = nil) -> some View {
        RecipientRow(model: model, lookup: model.lookup, field: field, onBottom: { onBottom(field, $0) }, onPickContacts: pick)
    }

    // MARK: People written to often

    private var showsFavourites: Bool {
        guard !model.lookup.favourites.isEmpty, !model.showsAllFields, model[.to].isEmpty, model.typed(in: .to).isEmpty else { return false }
        return model.focus == nil || model.focus == .to
    }

    private func pick(_ person: Recipient) {
        Haptic.tick()
        model.add([person], to: .to)
        model.setFocus(HTMLText.trimmed(model.subject).isEmpty ? .subject : .body)
    }

    // MARK: Copies and the sender

    private var summary: some View {
        Button { withAnimation(Motion.standard) { model.showsAllFields = true } } label: {
            FieldRow(label: Text("抄送、密送")) {
                Spacer(minLength: 0)
                if let account = model.account {
                    Text(plain: "发件人 \(account.email)").font(14).foregroundStyle(.ink3).lineLimit(1).truncationMode(.middle)
                }
            }
        }
        .buttonStyle(.plain)
        .accessibilityHint("展开抄送、密送和发件人")
    }

    private var sender: some View {
        FieldRow(label: Text("发件人")) {
            Menu {
                ForEach(app.accounts) { account in
                    Toggle(isOn: Binding { account.id == model.accountId } set: { _ in model.setAccount(account.id) }) {
                        Text(verbatim: account.email)
                        if account.canSend { Text(verbatim: app.name(of: account)) } else { Text("只收信") }
                    }
                }
            } label: {
                HStack(spacing: 7) {
                    if let account = model.account {
                        ProviderIcon(provider: account.provider, email: account.email, size: 20)
                        Text(verbatim: account.email).font(16.5).foregroundStyle(.ink).lineLimit(1).truncationMode(.middle)
                    }
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.up.chevron.down").font(.system(size: 13)).foregroundStyle(.ink3)
                }
                .contentShape(.rect.inset(by: -11))
            }
            .menuOrder(.fixed)
            .accessibilityLabel(Text(plain: "发件人 \(model.account?.email ?? "")"))
        }
    }

    // MARK: Subject

    private var subject: some View {
        FieldRow {
            ComposeField(
                model: model, field: .subject, text: Binding { model.subject } set: { model.subject = $0 }, label: String(localized: "主题"),
                prompt: String(localized: "主题"), weight: .semibold, onReturn: { model.setFocus(.body) })
        }
        .onTapGesture { model.setFocus(.subject) }
    }
}

/// An earlier attempt to send the message went wrong.
private struct FailureNote: View {
    var failure: ComposeFailure

    var body: some View {
        let date = DateText.full(failure.date)
        Notice(
            icon: "exclamationmark.circle",
            text: Text(plain: failure.detail.isEmpty ? "\(date) 没有发出去，草稿还在这里" : "\(date) 没有发出去，草稿还在这里。\(failure.detail)"),
            isWarning: true)
    }
}

/// A small shake of the head whenever `count` goes up.
private struct Shake: ViewModifier {
    var count: Int
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func body(content: Content) -> some View {
        content.keyframeAnimator(initialValue: CGFloat(0), trigger: reduceMotion ? 0 : count) { view, x in
            view.offset(x: x)
        } keyframes: { _ in
            KeyframeTrack {
                for x in [-7.0, 6, -4, 2, 0] { LinearKeyframe(x, duration: 0.068) }
            }
        }
    }
}
