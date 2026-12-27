import SwiftUI

/// The icon of a mail service, large, above the page that is about one mailbox.
struct LogoTile: View {
    var provider: ProviderKind
    var email = ""
    var size: CGFloat = 66
    /// Stands out from the page. On a card it lies flat.
    var isRaised = true

    var body: some View {
        ProviderIcon(provider: provider, email: email, size: size, radius: size / 3)
            .shadow(color: Color(hex: 0x183060, opacity: isRaised ? 0.16 : 0), radius: 8, y: 6)
    }
}

/// A page of the settings: groups of cells that scroll under the bar with the title.
struct AccountFrame<Content: View>: View {
    var title: Text
    var content: Content

    init(_ title: Text, @ViewBuilder content: () -> Content) {
        self.title = title
        self.content = content()
    }

    var body: some View {
        ScrollView {
            VStack(spacing: 0) { content }.frame(maxWidth: .infinity).padding(.top, 14).padding(.bottom, 10)
        }
        .sharesLabelWidth()
        .scrollDismissesKeyboard(.interactively)
        .background { Color.group.ignoresSafeArea() }
        .navigationTitle(title)
        .toolbarTitleDisplayMode(.inline)
    }
}

/// The page of a flow inside a sheet: it scrolls under the bar with the title.
struct SheetPage<Content: View>: View {
    var title: Text
    var content: Content

    init(_ title: Text, @ViewBuilder content: () -> Content) {
        self.title = title
        self.content = content()
    }

    var body: some View {
        ScrollView {
            VStack(spacing: 0) { content }.frame(maxWidth: .infinity).padding(.bottom, 16)
        }
        .sharesLabelWidth()
        .scrollDismissesKeyboard(.interactively)
        .background(Color.sheet)
        .containerBackground(Color.sheet, for: .navigation)
        .navigationTitle(title)
        .toolbarTitleDisplayMode(.inline)
    }
}

/// A cell whose value is chosen from a menu.
struct MenuCell<Items: View>: View {
    var title: Text
    var value: Text
    var items: Items

    init(_ title: Text, value: Text, @ViewBuilder items: () -> Items) {
        self.title = title
        self.value = value
        self.items = items()
    }

    var body: some View {
        Menu { items } label: { Cell(title) { CellValue(value, mark: .choice) }.foregroundStyle(.ink) }
            .buttonStyle(.cell)
            .accessibilityElement(children: .combine)
    }
}

/// A button in the text: a link to a page, or something small to do.
struct LinkButton: View {
    var title: LocalizedStringResource
    var size: CGFloat = 15
    var action: () -> Void

    init(_ title: LocalizedStringResource, size: CGFloat = 15, action: @escaping () -> Void) {
        self.title = title
        self.size = size
        self.action = action
    }

    var body: some View {
        Button(action: action) {
            Text(title).font(size, .medium).foregroundStyle(.brandText).frame(minHeight: 32).contentShape(.rect.inset(by: -6))
        }
        .buttonStyle(.pressable)
    }
}
