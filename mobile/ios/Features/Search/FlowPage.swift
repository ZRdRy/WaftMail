import SwiftUI

/// 逐封处理: the unread mail of the inbox one conversation at a time. Right is done, left is later, and the buttons
/// do the same. Where the cards and the buttons lie depends on the display; what can be done
/// with them does not.
struct FlowPage: View {
    @Environment(AppModel.self) private var app
    @Environment(\.presentedId) private var id
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var pile = FlowPile()
    @State private var grabbed: Grab?
    @State private var retries = 0

    /// A card in the hand: where it was when it was taken, and whether letting go would throw it.
    private struct Grab {
        var card: FlowCard
        var start: CGSize
        var isArmed = false
    }

    private struct Trigger: Hashable {
        var revision: Int
        var retries: Int
    }

    var body: some View {
        GeometryReader { page in
            let plan = FlowPlan(page.size, fold: page.fold, safeTop: page.safeAreaInsets.top)
            FlowLayout(plan: plan, isOver: pile.isFinished) {
                GlassIconButton("关闭", icon: "xmark") { app.router.dismiss() }
                    .keyboardShortcut(.cancelAction)
                    .flowPart(.close)
                    .accessibilitySortPriority(7)
                progress.flowPart(.progress).accessibilitySortPriority(6)
                GlassIconButton("撤销", icon: "arrow.uturn.backward") { pile.stepBack(in: app) }
                    .disabled(pile.done.isEmpty)
                    .flowPart(.undo)
                    .accessibilitySortPriority(5)
                // A card on its way passes over everything but the buttons.
                deck(plan.shape).holdsNotes(plan.shape == .side).zIndex(1).flowPart(.cards).accessibilitySortPriority(4)
                buttons(plan.shape).zIndex(2).flowPart(.buttons).accessibilitySortPriority(3)
                if plan.shape == .pages {
                    Text(pile.isFinished ? "刚才处理的" : "接下来")
                        .font(16, .bold)
                        .lineLimit(1)
                        .opacity(pile.isLoaded && !(pile.isFinished && pile.done.isEmpty) ? 1 : 0)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
                        .accessibilityAddTraits(.isHeader)
                        .flowPart(.heading)
                        .accessibilitySortPriority(2.5)
                        .transition(.opacity)
                    FlowNext(pile: pile).holdsNotes().flowPart(.next).accessibilitySortPriority(2).transition(.opacity)
                }
                if plan.shape == .laptop, let card = pile.top {
                    FlowPad(actions: actions(card)).gesture(sideways).holdsNotes().flowPart(.pad).accessibilitySortPriority(3.5).transition(.opacity)
                }
            }
            .accessibilityElement(children: .contain)
            .background { sky(plan) }
            .animation(Motion.standard, value: plan)
            .animation(.easeOut(duration: 0.6), value: pile.isFinished)
            // How far a card goes to be out of sight.
            .onChange(of: page.size, initial: true) { pile.room = CGSize(width: page.size.width, height: page.size.height + 108) }
        }
        .task(id: Trigger(revision: app.mailRevision, retries: retries)) { await pile.update(in: app) }
        .accessibilityAction(.escape) { app.router.dismiss() }
        .onChange(of: pile.top?.id) {
            guard isInView, let thread = pile.top?.thread else { return }
            AccessibilityNotification.Announcement("\(thread.participants.last?.displayName ?? ""), \(thread.title)").post()
        }
    }

    /// No letter was opened from it, or that is closed again.
    private var isInView: Bool { app.router.presented.first { $0.id == id }?.path.isEmpty != false }

    // MARK: Header

    private var progress: some View {
        VStack(spacing: 7) {
            Text(pile.isFinished ? "处理完了" : "还剩 \(pile.remaining) 封")
                .font(16, .bold)
                .contentTransition(.numericText())
                .lineLimit(1)
                .opacity(pile.isLoaded ? 1 : 0)
            Capsule().fill(Color.ink.opacity(0.11)).frame(height: 4)
                .overlay {
                    GeometryReader { bar in Capsule().fill(.brand).frame(width: bar.size.width * pile.progress) }
                }
                .padding(.horizontal, 22)
        }
        .animation(.easeOut(duration: 0.5), value: pile.progress)
        .accessibilityElement(children: .combine)
    }

    // MARK: Cards

    /// Why there is no card to show.
    private var failure: String? { pile.queue.isEmpty ? pile.failure : nil }

    private func deck(_ shape: FlowPlan.Shape) -> some View {
        ZStack {
            if pile.isFinished {
                ending.transition(reduceMotion ? .opacity : .opacity.combined(with: .offset(y: 24)))
            } else if let failure {
                FailedLoad(title: "邮件没有读出来", reason: failure) { retries += 1 }
            }
            ForEach(pile.drawn) { card in
                let isHere = card.outcome == nil, depth = pile.depth(of: card)
                FlowCardView(
                    card: card, isTop: depth == 0, onStar: { pile.toggleStar(in: app) },
                    // On a table they lie below the fold, with everything else for the hand.
                    actions: shape == .laptop ? nil : actions(card)
                )
                .modifier(FlowDepth(depth: CGFloat(depth)))
                .modifier(FlowThrow(card: card, offset: reduceMotion && !isHere ? .zero : card.offset, tilts: !reduceMotion))
                // One that has gone rests outside, but a display that unfolds is suddenly larger.
                .opacity(isHere || card.isFlying && !reduceMotion ? 1 : 0)
                .zIndex(isHere ? Double(-depth) : 1)
                .allowsHitTesting(isHere && depth == 0)
                .accessibilityHidden(!isHere || depth > 0)
                .accessibilityAction(named: "完成") { pile.finish(.archive, in: app) }
                .accessibilityAction(named: "稍后") { pile.finish(.snooze, in: app) }
                .transition(.opacity)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .animation(.easeOut(duration: 0.6), value: pile.isFinished)
        .gesture(sideways)
    }

    private func actions(_ card: FlowCard) -> FlowActions { FlowActions(pile: pile, card: card) { open(card) } }

    private var sideways: SidewaysPan { SidewaysPan(onBegan: grab, onMoved: move, onEnded: letGo) }

    /// Takes the top card, also when it is still on its way back.
    private func grab() {
        guard let card = pile.top else { return }
        grabbed = Grab(card: card, start: card.shown, isArmed: abs(card.shown.width) > 96)
        pile.drag(card, to: card.shown)
    }

    private func move(_ translation: CGSize) {
        guard let grab = grabbed, grab.card === pile.top else { return }
        let offset = CGSize(width: grab.start.width + translation.width, height: grab.start.height + translation.height * 0.25)
        pile.drag(grab.card, to: offset)
        let isArmed = abs(offset.width) > 96
        if isArmed != grab.isArmed {
            grabbed?.isArmed = isArmed
            if isArmed { Haptic.tick() }
        }
    }

    /// A throw counts where the card would come to rest.
    private func letGo(_ velocity: CGFloat?) {
        guard let card = grabbed?.card else { return }
        grabbed = nil
        let x = card.offset.width, landing = x + (velocity ?? 0) * 0.099 * 1.2
        if let velocity, card === pile.top, abs(landing) > 120, (landing > 0) == (x > 0) {
            pile.finish(landing > 0 ? .archive : .snooze, velocity: velocity, in: app)
        } else if card.outcome == nil {
            pile.release(card, velocity: velocity ?? 0)
        }
    }

    /// What is done with the letter there is done with its card as well.
    private func open(_ card: FlowCard) { app.router.push(.thread(ThreadRef(id: card.id, order: pile.queue.map(\.id)))) }

    // MARK: Buttons

    private func buttons(_ shape: FlowPlan.Shape) -> some View {
        let columns = switch shape {
        case .column, .laptop: 4
        case .pages: 2
        case .side: 1
        }
        return GlassEffectContainer(spacing: 12) {
            FlowKeys(columns: columns, widest: shape == .column ? 92 : .infinity) {
                button("稍后", detail: "明早 9 点", icon: "clock", in: shape) { pile.finish(.snooze, in: app) }.shortcut(.snooze)
                button("删除", icon: "trash", in: shape) { pile.finish(.trash, in: app) }.shortcut(.trash)
                button("回复", icon: "arrowshape.turn.up.left", in: shape) { pile.reply(in: app) }.shortcut(.reply)
                button("完成", detail: "移到归档", icon: "checkmark", isProminent: true, in: shape) { pile.finish(.archive, in: app) }.shortcut(.archive)
            }
        }
        .padding(.bottom, 4)
        .atBottomEdge()
        .disabled(pile.top == nil)
        .opacity(pile.isFinished || failure != nil ? 0 : 1)
        .animation(.easeOut(duration: 0.3), value: pile.isFinished)
    }

    private func button(
        _ title: LocalizedStringKey, detail: LocalizedStringKey? = nil, icon: String, isProminent: Bool = false, in shape: FlowPlan.Shape, action: @escaping () -> Void
    ) -> some View {
        // Where there is room for it, a button is as large as the finger that has the whole page to rest on.
        let (height, size): (CGFloat, CGFloat) = switch shape {
        case .column: (70, 20)
        case .side: (56, 20)
        case .pages: (78, 23)
        case .laptop: (92, 26)
        }
        // Where the mail goes. Beside large letters, buttons below each other have no room for it.
        let place = shape == .side && typeSize.isAccessibilitySize ? nil : detail
        return Button(action: action) {
            VStack(spacing: 3) {
                Image(systemName: icon).font(.system(size: size, weight: .medium)).frame(height: size + 4)
                Text(title).font(size * 0.625, .medium).lineLimit(1).minimumScaleFactor(0.4)
                // It stands where the corners begin.
                if let place { Text(place).font(size * 0.5).opacity(0.72).lineLimit(1).minimumScaleFactor(0.3).padding(.horizontal, 4) }
            }
            .padding(.horizontal, 4)
            .padding(.vertical, place == nil ? 0 : 5)
            .foregroundStyle(isProminent ? .white : .ink)
            .frame(maxWidth: .infinity, minHeight: height, maxHeight: .infinity)
            .contentShape(.rect)
            .glassEffect(isProminent ? .regular.tint(.brand).interactive() : .regular.interactive(), in: .rect(cornerRadius: 26, style: .continuous))
        }
        .buttonStyle(.plain)
    }

    // MARK: Around the cards

    private func sky(_ plan: FlowPlan) -> some View {
        LinearGradient(stops: [
            .init(color: .skyTop, location: 0),
            .init(color: .skyBottom, location: 0.46),
            .init(color: .skyBottom.opacity(0), location: 0.86),
        ], startPoint: .top, endPoint: .bottom)
            .background(.group)
            .overlay(alignment: .topLeading) {
                // Beside a list it would run through the words; there it comes up when all is done.
                Breeze().stroke(Color.breeze, style: StrokeStyle(lineWidth: 1.5, lineCap: .round))
                    .frame(maxWidth: plan.shape == .pages ? plan.cards.maxX : nil, minHeight: 240, maxHeight: 240)
                    .offset(y: 60)
                    .opacity(plan.shape == .pages && !pile.isFinished ? 0 : 1)
            }
            .ignoresSafeArea()
            .accessibilityHidden(true)
    }

    /// The picture makes way for the words and the buttons where there is little height. If that is still not enough, they scroll.
    private var ending: some View {
        ViewThatFits(in: .vertical) {
            VStack(spacing: 0) {
                Envelope(width: 150, drift: .floating)
                words(isSmall: false).padding(.top, 26)
            }
            VStack(spacing: 0) {
                Envelope(width: 84, drift: .floating)
                words(isSmall: true).padding(.top, 12)
            }
            words(isSmall: true)
            ScrollView { words(isSmall: true).frame(maxWidth: .infinity) }
        }
    }

    private func words(isSmall: Bool) -> some View {
        VStack(spacing: 0) {
            Text("待处理已清空").font(isSmall ? 20 : 26, .bold).balanced()
            Text(verbatim: summary).font(16).foregroundStyle(.ink2).lineSpacing(2).balanced().padding(.top, 6)
            // Beside each other where there is little height.
            ViewThatFits(in: .horizontal) {
                if isSmall { HStack(spacing: 12) { ways(isSmall) } }
                VStack(spacing: 12) { ways(isSmall) }
            }
            .padding(.top, isSmall ? 14 : 30)
        }
        .padding(.horizontal, 24)
    }

    @ViewBuilder private func ways(_ isSmall: Bool) -> some View {
        way("回到收件箱", isSmall) { app.router.dismiss() }
        if pile.hasRead { way("继续看已读的", isSmall) { Task { await pile.goOn(in: app) } } }
    }

    private func way(_ title: LocalizedStringKey, _ isSmall: Bool, action: @escaping () -> Void) -> some View {
        Button(title, action: action)
            .font(17, .semibold)
            .foregroundStyle(.brandText)
            .lineLimit(1)
            .padding(.horizontal, 26)
            .frame(minHeight: isSmall ? 44 : 50)
            .background(.card, in: .capsule)
            .buttonStyle(.pressable)
    }

    /// What was done, for the end.
    private var summary: String {
        let parts = [
            (pile.count(.archive), String(localized: "完成 \(pile.count(.archive)) 封")),
            (pile.count(.snooze), String(localized: "稍后 \(pile.count(.snooze)) 封")),
            (pile.count(.trash), String(localized: "删除 \(pile.count(.trash)) 封")),
        ].filter { $0.0 > 0 }.map(\.1)
        guard parts.isEmpty else { return parts.formatted(.list(type: .and, width: .narrow)) }
        return pile.includesRead ? String(localized: "收件箱里没有待处理的邮件") : String(localized: "收件箱里没有未读邮件")
    }
}
