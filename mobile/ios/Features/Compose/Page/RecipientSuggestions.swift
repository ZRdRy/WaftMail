import SwiftUI

/// The people that fit what is typed. They cover the page below the field.
struct RecipientSuggestions: View {
    var lookup: RecipientLookup

    var body: some View {
        ScrollView {
            VStack(spacing: 0) {
                ForEach(lookup.suggestions) { suggestion in
                    Button { lookup.pick(suggestion) } label: { row(suggestion) }.buttonStyle(.cell)
                }
            }
        }
        .scrollBounceBehavior(.basedOnSize)
        .background(Color.composePaper)
    }

    private func row(_ suggestion: RecipientLookup.Suggestion) -> some View {
        HStack(spacing: 12) {
            if suggestion.isCompletion {
                Image(systemName: "at").font(.system(size: 19)).foregroundStyle(.brand).frame(width: 32, height: 32).accessibilityHidden(true)
                Text(verbatim: suggestion.person.email).font(17).lineLimit(1).truncationMode(.middle)
            } else {
                Avatar(name: suggestion.person.name, email: suggestion.person.email, size: 32)
                PersonName(person: suggestion.person)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 9)
        .frame(minHeight: 52)
        .contentShape(.rect)
    }
}

/// A name with the address below it.
struct PersonName: View {
    var person: Recipient

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(verbatim: person.title).font(17)
            if !person.name.isEmpty { Text(verbatim: person.email).font(13).foregroundStyle(.ink3) }
        }
        .lineLimit(1)
        .truncationMode(.middle)
        .accessibilityElement(children: .combine)
    }
}

/// The people written to most, for a message that goes to nobody yet.
struct FavouritesStrip: View {
    var people: [Recipient]
    var pick: (Recipient) -> Void

    var body: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 2) {
                ForEach(people) { person in
                    Button { pick(person) } label: {
                        VStack(spacing: 7) {
                            Avatar(name: person.name, email: person.email, size: 52)
                            Text(verbatim: firstName(of: person)).font(13).foregroundStyle(.ink2).lineLimit(1).frame(maxWidth: 66)
                        }
                        .frame(width: 70)
                    }
                    .buttonStyle(.pressable(0.94))
                    .accessibilityLabel(Text(verbatim: person.title))
                }
            }
            .padding(.leading, 11)
            .padding(.trailing, 20)
            .padding(.top, 12)
            .padding(.bottom, 13)
        }
        .scrollIndicators(.hidden)
        // Buttons at the side of the page, as on an iPhone Duo, have nobody below them.
        .clipped()
        .overlay(alignment: .bottom) { Color.hairline.frame(height: 0.5).padding(.horizontal, 20) }
    }

    private func firstName(of person: Recipient) -> String {
        person.title.split(separator: person.name.isEmpty ? "@" : " ").first.map(String.init) ?? person.title
    }
}
