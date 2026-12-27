import Foundation

/// Everyone the mail code knows from the mail of all mailboxes, and those imported.
nonisolated struct ContactBook: Sendable {
    struct Person: Identifiable, Hashable, Sendable {
        var name: String
        var email: String
        /// The name and the address, ready to compare with what is typed.
        fileprivate var words: String
        /// The name in Latin letters without spaces, so that a Chinese one is found by its sound.
        fileprivate var sound: String
        var id: String { email }

        init(name: String, email: String) {
            self.name = name
            self.email = email
            words = ContactBook.fold("\(name)\n\(email)")
            sound = ContactBook.fold(name.applyingTransform(.toLatin, reverse: false) ?? "").replacing(" ", with: "")
        }
    }

    /// Those written with most, then the others by name.
    var frequent: [Person]
    var others: [Person]
    /// All of them as a file for other apps.
    var csv: String

    var count: Int { frequent.count + others.count }

    /// Those whose name, address or sound contains what was typed.
    func matching(_ typed: String) -> ContactBook {
        let words = Self.fold(typed.trimmingCharacters(in: .whitespaces))
        guard !words.isEmpty else { return self }
        let sound = words.replacing(" ", with: "")
        let fits = { (person: Person) in person.words.contains(words) || person.sound.contains(sound) }
        return ContactBook(frequent: frequent.filter(fits), others: others.filter(fits), csv: csv)
    }

    private static func fold(_ text: String) -> String {
        text.folding(options: [.caseInsensitive, .diacriticInsensitive, .widthInsensitive], locale: nil)
    }

    @concurrent static func load(from core: CoreClient) async throws -> ContactBook {
        async let suggested = core.contacts(matching: "")
        let csv = try await core.exportContacts()
        let people = people(in: csv).map { Person(name: $0.name, email: $0.email) }
        let known = Dictionary(people.map { ($0.email, $0) }) { first, _ in first }
        // Those only imported so far have no mail to count.
        let frequent = try await suggested.filter { $0.score > 0 }.compactMap { known[$0.email] }
        let isFrequent = Set(frequent.map(\.email))
        let others = people.filter { !isFrequent.contains($0.email) }.sorted {
            ($0.name.isEmpty ? $0.email : $0.name).localizedStandardCompare($1.name.isEmpty ? $1.email : $1.name) == .orderedAscending
        }
        return ContactBook(frequent: frequent, others: others, csv: csv)
    }

    /// How many there are, without getting them ready for a search.
    @concurrent static func count(in core: CoreClient) async throws -> Int { people(in: try await core.exportContacts()).count }

    // MARK: The file

    /// The people of the file the mail code writes: a name and an address in each row.
    private static func people(in csv: String) -> [(name: String, email: String)] {
        rows(of: csv).dropFirst().compactMap { row in
            guard row.count >= 2, !row[1].isEmpty else { return nil }
            return (plain(row[0]), plain(row[1]))
        }
    }

    /// Reads one Unicode scalar at a time: a `Character` could join a quote with the accent after it.
    private static func rows(of csv: String) -> [[String]] {
        var rows: [[String]] = []
        var row: [String] = []
        var cell = String.UnicodeScalarView()
        var isQuoted = false
        var last: Unicode.Scalar?
        for scalar in csv.unicodeScalars.drop(while: { $0 == "\u{feff}" }) {
            defer { last = scalar }
            switch scalar {
            case "\"":
                // Two of them inside a quoted cell stand for one.
                if !isQuoted, last == "\"" { cell.append(scalar) }
                isQuoted.toggle()
            case "," where !isQuoted:
                row.append(String(cell))
                cell = .init()
            case "\n" where !isQuoted:
                rows.append(row + [String(cell)])
                row = []
                cell = .init()
            case "\r" where !isQuoted:
                break
            default:
                cell.append(scalar)
            }
        }
        if !cell.isEmpty || !row.isEmpty { rows.append(row + [String(cell)]) }
        return rows
    }

    /// A cell a spreadsheet would take for a formula has an apostrophe in front.
    private static func plain(_ cell: String) -> String {
        guard cell.hasPrefix("'") else { return cell }
        let rest = cell.dropFirst()
        let start = rest.drop { $0 == "'" }.drop { $0 == " " }.unicodeScalars.first
        return start.map { "=+-@\t\r\n＝＋－＠".unicodeScalars.contains($0) } ?? false ? String(rest) : cell
    }

    /// The text of a file from another app, whichever way it was written.
    static func text(of data: Data) -> String? {
        if data.starts(with: [0xff, 0xfe]) || data.starts(with: [0xfe, 0xff]) { return String(data: data, encoding: .utf16) }
        if let text = String(data: data, encoding: .utf8) { return text }
        // Older mail programs in China.
        let chinese = CFStringConvertEncodingToNSStringEncoding(CFStringEncoding(CFStringEncodings.GB_18030_2000.rawValue))
        return String(data: data, encoding: String.Encoding(rawValue: chinese))
    }
}
