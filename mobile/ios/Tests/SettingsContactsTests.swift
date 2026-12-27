import Foundation
import Testing
@testable import Waft

/// The contacts page against the mail code itself, and files that come from other apps.
@MainActor @Suite(.serialized) struct SettingsContactsTests {
    let core = AppModel.shared.core

    init() async throws {
        let end = Date.now.addingTimeInterval(20)
        while Date.now < end {
            if case .ready = AppModel.shared.phase { return }
            try await Task.sleep(for: .milliseconds(50))
        }
        Issue.record("The fictional mailbox did not open")
    }

    @Test func everyoneIsListedOnce() async throws {
        let book = try await ContactBook.load(from: core)
        let people = book.frequent + book.others
        #expect(!book.frequent.isEmpty)
        #expect(Set(people.map(\.email)).count == people.count)
        #expect(people.count == book.count)
        #expect(try await ContactBook.count(in: core) == book.count)
    }

    @Test func oddNamesSurviveTheWayThroughTheFile() async throws {
        let names = [
            "comma": "Lin, Xiaowen", "quote": "周 \"老\" 宁", "sum": "=SUM(A1)", "apostrophe": "'t Hooft",
            "lines": "两行\n名字", "accent": "\u{301}E", "none": "",
        ]
        let rows = names.map { address, name in "\"\(name.replacing("\"", with: "\"\""))\",\(address)@import.example" }
        let csv = "Name,Email\n" + rows.joined(separator: "\n") + "\nNobody,not an address"

        let found = try await core.previewContactImport(csv)
        #expect(found == ContactImport(added: names.count, duplicates: 0, invalid: 1))
        #expect(try await core.importContacts(csv) == found)
        #expect(try await core.previewContactImport(csv) == ContactImport(added: 0, duplicates: names.count, invalid: 1))

        let book = try await ContactBook.load(from: core)
        for (address, name) in names {
            let person = book.others.first { $0.email == "\(address)@import.example" }
            #expect(person?.name == name, "\(address): without mail nobody is written with most")
        }
    }

    @Test func aChineseNameIsFoundByItsSound() {
        let book = ContactBook(frequent: [ContactBook.Person(name: "林晓雯", email: "x@studio.example")], others: [], csv: "")
        for typed in ["", "林", "晓雯 ", "lin", "LinXiao", "xiao wen", "STUDIO"] { #expect(book.matching(typed).count == 1, "\(typed)") }
        #expect(book.matching("zhou").count == 0)
    }

    @Test func filesAreReadInTheEncodingTheyWereWrittenIn() throws {
        let text = "姓名,邮箱\n周宁,zhou@example.com"
        let chinese = CFStringConvertEncodingToNSStringEncoding(CFStringEncoding(CFStringEncodings.GB_18030_2000.rawValue))
        for encoding in [String.Encoding.utf8, .utf16, String.Encoding(rawValue: chinese)] {
            #expect(ContactBook.text(of: try #require(text.data(using: encoding))) == text, "\(encoding)")
        }
    }
}
