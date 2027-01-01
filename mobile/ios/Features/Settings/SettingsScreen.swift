import SwiftUI

/// The pages of the settings, except the one about a single mailbox and the backup.
struct SettingsScreen: View {
    var page: SettingsPage
    @Environment(AppModel.self) private var app

    var body: some View {
        switch page {
        case .root: SettingsRootPage()
        case .general: GeneralSettings()
        case .notifications: NotificationSettings()
        case .swipes: SwipeSettings()
        case .lock: LockSettings()
        case .reading: ReadingSettings()
        case .imageSenders: ImageSendersPage()
        case .writing: WritingSettings()
        case .translation: TranslationSettings(app: app)
        case .ai: AISettings(app: app)
        case .aiReply: AIReplyPresetsPage()
        case .todos: TodoSettings()
        case .contacts: ContactsPage()
        case .shortcuts: ShortcutsPage()
        case .about: AboutPage()
        case .accountOrder: AccountOrderPage()
        case .account, .backup: EmptyView()
        }
    }
}

/// The frame of a settings page: groups of cells that scroll under a bar with the page's title.
struct SettingsFrame<Content: View>: View {
    var title: LocalizedStringResource
    var content: Content

    init(_ title: LocalizedStringResource, @ViewBuilder content: () -> Content) {
        self.title = title
        self.content = content()
    }

    var body: some View {
        ScrollView {
            VStack(spacing: 0) { content }.padding(.top, 14).padding(.bottom, 10)
        }
        .scrollDismissesKeyboard(.interactively)
        .background { Color.group.ignoresSafeArea() }
        .navigationTitle(Text(title))
        .toolbarTitleDisplayMode(.inline)
    }
}

/// The same frame for long lists, and for rows that can be swiped away or dragged into another
/// order: a system list that looks like the groups of cells.
struct SettingsList<Content: View>: View {
    var title: LocalizedStringResource
    var content: Content

    init(_ title: LocalizedStringResource, @ViewBuilder content: () -> Content) {
        self.title = title
        self.content = content()
    }

    var body: some View {
        List { content.listRowBackground(Color.card) }
            .listStyle(.insetGrouped)
            .listSectionSpacing(22)
            .environment(\.defaultMinListRowHeight, 52)
            .contentMargins(.top, 14, for: .scrollContent)
            .scrollContentBackground(.hidden)
            .scrollDismissesKeyboard(.interactively)
            .background { Color.group.ignoresSafeArea() }
            .navigationTitle(Text(title))
            .toolbarTitleDisplayMode(.inline)
    }
}

/// A group of cells in a `SettingsList`.
struct SettingsSection<Content: View>: View {
    var header: Text?
    var footer: Text?
    /// Where the lines between the cells start.
    var inset: CGFloat
    var content: Content

    init(_ header: Text? = nil, footer: Text? = nil, inset: CGFloat = 16, @ViewBuilder content: () -> Content) {
        self.header = header
        self.footer = footer
        self.inset = inset
        self.content = content()
    }

    var body: some View {
        Section {
            content
                .listRowInsets(EdgeInsets())
                .listRowSeparatorTint(.hairline)
                .alignmentGuide(.listRowSeparatorLeading) { _ in inset }
                .alignmentGuide(.listRowSeparatorTrailing) { $0.width - 16 }
        } header: {
            header?
                .font(13, .semibold)
                .foregroundStyle(.ink2)
                .listRowInsets(EdgeInsets(top: 0, leading: 16, bottom: 7, trailing: 16))
        } footer: {
            footer?
                .font(13)
                .lineSpacing(2.5)
                .foregroundStyle(.ink3)
                .listRowInsets(EdgeInsets(top: 8, leading: 16, bottom: 0, trailing: 16))
        }
    }
}

extension Transaction {
    /// For what a page learns while it opens: that is no change, so nothing moves.
    static var still: Transaction {
        var still = Transaction()
        still.disablesAnimations = true
        return still
    }
}

extension AppModel {
    /// One of the settings kept with the mail, for a control that changes it.
    func binding<Value>(_ setting: WritableKeyPath<AppSettings, Value>) -> Binding<Value> {
        Binding { self.settings[keyPath: setting] } set: { value in self.updateSettings { $0[keyPath: setting] = value } }
    }

    func openAISettings() { router.push(.settings(.ai)) }
}
