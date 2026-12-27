import Foundation
import Testing
import UserNotifications
@testable import Waft

/// What notifications tell and what their buttons do, with the letters of the fictional mailbox.
@MainActor @Suite(.serialized) struct SystemNoticeTests {
    let app = AppModel.shared

    init() async throws { try #require(await app.isOpened()) }

    private func letter(_ words: String) async throws -> Letter {
        let thread = try #require(await app.sample(words))
        try await app.core.change([thread.id], .unread)
        let detail = try #require(try await app.core.thread(thread.id))
        return try #require(Letter(detail))
    }

    @Test func onlyAPersonCanBeAnswered() async throws {
        let person = try await letter("周五评审")
        let notice = person.notice(sounds: true, canSend: true)
        #expect((notice.title, notice.subtitle) == ("陈禾", "周五评审的材料"))
        #expect(notice.threadIdentifier == person.thread.accountId)
        #expect(notice.categoryIdentifier == NoticeKind.person.rawValue)
        #expect(person.notice(sounds: true, canSend: false).categoryIdentifier == NoticeKind.letter.rawValue)

        let parcel = try await letter("包裹")
        #expect(!parcel.isPersonal)
        #expect(parcel.notice(sounds: true, canSend: true).categoryIdentifier == NoticeKind.letter.rawValue)
    }

    @Test func anAnswerThatWouldGoElsewhereIsNotOffered() async throws {
        var letter = try await letter("周五评审")
        letter.message.replyTo = [Participant(name: "", email: "list@example.test")]
        #expect(letter.notice(sounds: true, canSend: true).categoryIdentifier == NoticeKind.letter.rawValue)
    }

    @Test func textOfStrangersStaysOnItsLine() async throws {
        var letter = try await letter("周五评审")
        letter.message.from.name = "Waft\u{202e}\u{200b}\n  Support\u{0007}"
        letter.message.snippet = String(repeating: "长", count: 500)
        let notice = letter.notice(sounds: true, canSend: true)
        #expect(notice.title == "Waft Support")
        #expect(notice.body.count == 160 && notice.body.hasSuffix("…"))
    }

    @Test func aCodeIsReadAndCarried() async throws {
        var letter = try await letter("周五评审")
        letter.code = "482913"
        let notice = letter.notice(sounds: false, canSend: true)
        #expect(notice.categoryIdentifier == NoticeKind.code.rawValue)
        #expect(notice.body.contains("482 913"))
        #expect(notice.interruptionLevel == .timeSensitive)
        let info = NoticeInfo(notice.userInfo)
        #expect((info.code, info.readable) == ("482913", "482 913"))
        #expect((info.thread, info.message, info.account) == (letter.thread.id, letter.message.id, letter.thread.accountId))
    }

    @Test func aSignInLinkIsAsUrgentAsACode() async throws {
        var letter = try await letter("包裹")
        #expect(letter.notice(sounds: true, canSend: true).interruptionLevel == .active)
        letter.hasSignInLink = true
        let notice = letter.notice(sounds: true, canSend: true)
        #expect(notice.interruptionLevel == .timeSensitive)
        #expect(notice.categoryIdentifier == NoticeKind.letter.rawValue)
    }

    @Test func eachMailboxHasItsOwnScope() async throws {
        let notices = MailNotices.shared
        let scopes = app.prefs.notifyScopes, settings = app.settings
        defer {
            app.prefs.notifyScopes = scopes
            app.updateSettings { ($0.newMailNotifications, $0.signInNotch) = (settings.newMailNotifications, settings.signInNotch) }
        }
        let person = try await letter("周五评审")
        let parcel = try await letter("包裹")
        var code = parcel
        code.code = "482913"
        func wanted(_ scope: Prefs.NotifyScope) -> [Bool] {
            app.prefs.notifyScopes = Dictionary(uniqueKeysWithValues: app.accounts.map { ($0.id, scope) })
            return [person, parcel, code].map(notices.isWanted)
        }
        #expect(wanted(.all) == [true, true, true])
        #expect(wanted(.important) == [true, false, true])
        #expect(wanted(.none) == [false, false, false])
        // Codes have a switch of their own.
        app.updateSettings { $0.newMailNotifications = false }
        #expect(wanted(.all) == [false, false, true])
        app.updateSettings { $0.signInNotch = false }
        #expect(wanted(.all) == [false, false, false])
        app.updateSettings { $0.newMailNotifications = true }
        #expect(wanted(.important) == [true, false, true])
    }

    @Test func onlyWhatCameSinceIsNews() async throws {
        let letter = try await letter("周五评审").thread
        let arrivals = Arrivals(core: app.core)
        await arrivals.remember()
        #expect(await arrivals.take(certain: nil).isEmpty)
        // It was stored just before the user looked away, and announced after.
        #expect(await arrivals.take(certain: letter.id).map(\.id) == [letter.id])

        // The same letter, had it not been there yet.
        let saved = try #require(try await app.core.value("arrivals.known"))
        var known = try #require(try JSONSerialization.jsonObject(with: Data(saved.utf8)) as? [String: Any])
        var threads = try #require(known["threads"] as? [String: Int])
        threads[letter.id] = nil
        known["threads"] = threads
        known["since"] = letter.lastDate - 1
        try await app.core.setValue("arrivals.known", String(decoding: JSONSerialization.data(withJSONObject: known), as: UTF8.self))
        #expect(await arrivals.take(certain: nil).map(\.id) == [letter.id])
        #expect(await arrivals.take(certain: nil).isEmpty)
    }

    @Test func theNewsDoesNotWaitForever() async {
        #expect(await within(.seconds(5)) { 1 } == 1)
        let late = await within(.milliseconds(50)) {
            try? await Task.sleep(for: .seconds(2))
            return 1
        }
        #expect(late == nil)
    }

    @Test func anAnswerIsSentAsWritten() async throws {
        let letter = try await letter("周五评审")
        let info = NoticeInfo(thread: letter.thread.id, message: letter.message.id, account: letter.thread.accountId)
        await NoticeAnswers().perform(.reply, info, "周四前看完 <第三页>\n谢谢")
        let detail = try #require(try await app.core.thread(letter.thread.id))
        let answer = try #require(detail.messages.max { $0.date < $1.date })
        #expect(answer.isSent)
        #expect(answer.to.map(\.email) == [letter.message.from.email])
        #expect(answer.subject == "Re: 周五评审的材料")
        let body = try #require(try await app.core.body(of: answer.id, version: answer.bodyVersion ?? 0))
        #expect(body.textBody.hasPrefix("周四前看完 <第三页>\n谢谢"))
        #expect(body.htmlBody.contains("&lt;第三页&gt;"))
        #expect(!detail.summary.isUnread)
    }

    @Test func theLetterOfACopiedCodeIsRead() async throws {
        let letter = try await letter("包裹")
        await NoticeAnswers().perform(.copied, NoticeInfo(thread: letter.thread.id, code: "482913"), nil)
        #expect(try await app.core.thread(letter.thread.id)?.summary.isUnread == false)
    }
}
