import Foundation
import Testing
@testable import Waft

private func person(_ address: String, _ name: String = "") -> Participant { Participant(name: name, email: address) }

private func mail(
    from: Participant, to: [Participant] = [], cc: [Participant] = [], replyTo: [Participant]? = [], subject: String = "评审", html: String = "", text: String = "",
    date: Int = 0, isDraft: Bool = false
) -> MessageDetail {
    var message = MessageDetail(
        id: "m", threadId: "t", accountId: "a", rfcMessageId: "<1@example.com>", subject: subject, snippet: "", from: from, to: to, cc: cc, bcc: [],
        date: date, isUnread: false, isStarred: false, isAnswered: false, isSent: false, isDraft: isDraft, isSpam: false, htmlBody: html, textBody: text,
        trackerCount: 0, trackerVendors: [], attachments: [])
    message.replyTo = replyTo
    return message
}

/// Who an answer goes to, and what it hangs on to.
@MainActor struct ComposeReplyTests {
    private let chen = person("chenhe@qichuan.example", "陈禾")
    private let me = person("Yuan@Studio.example", "沈予安")
    private let su = person("suli@studio.example", "苏黎")
    private let mine = "yuan@studio.example"

    @Test func anAnswerGoesToTheSender() {
        let fields = ReplyFields(to: mail(from: chen, to: [me, su]), mode: .reply, own: mine)
        #expect(fields.to == ["chenhe@qichuan.example"] && fields.cc.isEmpty)
        #expect(fields.subject == "Re: 评审")
        #expect(fields.inReplyTo == "<1@example.com>" && fields.references == "<1@example.com>")
        #expect(fields.notice == nil)
    }

    @Test func anAnswerToAllLeavesOutTheWritersOwnAddresses() {
        let message = mail(from: chen, to: [me, su, person("SULI@studio.example")], cc: [person("yuan.alt@example.com"), person("ops@example.com")])
        let fields = ReplyFields(to: message, mode: .replyAll, own: mine, others: ["Yuan.Alt@example.com"])
        #expect(fields.to == ["chenhe@qichuan.example", "suli@studio.example"])
        #expect(fields.cc == ["ops@example.com"])
    }

    @Test func aReplyAddressComesFirstAndIsMentioned() {
        let fields = ReplyFields(to: mail(from: chen, to: [me], replyTo: [person("list@example.com")]), mode: .reply, own: mine)
        #expect(fields.to == ["list@example.com"])
        #expect(fields.notice?.contains("list@example.com") == true)
        // Mail from before reply addresses were kept.
        #expect(ReplyFields(to: mail(from: chen, replyTo: nil), mode: .reply, own: mine).notice != nil)
    }

    @Test func oneOwnMailIsContinuedWithThePeopleItWentTo() {
        let fields = ReplyFields(to: mail(from: me, to: [chen], replyTo: [me]), mode: .reply, own: mine)
        #expect(fields.to == ["chenhe@qichuan.example"] && fields.notice == nil)
    }

    @Test func aForwardedMailGoesToNobodyYet() {
        let fields = ReplyFields(to: mail(from: chen, to: [me], subject: "Re: 评审"), mode: .forward, own: mine)
        #expect(fields.to.isEmpty && fields.cc.isEmpty && fields.inReplyTo == nil)
        #expect(fields.subject == "Fwd: Re: 评审")
        #expect(ReplyFields(to: mail(from: chen, subject: "RE: 评审"), mode: .reply, own: mine).subject == "RE: 评审")
    }

    @Test func draftsAreNotAnswered() {
        let messages = [mail(from: chen), mail(from: su), mail(from: me, isDraft: true)]
        #expect(ReplyFields.latest(of: messages)?.from == su)
    }

    // MARK: The original

    @Test func theOriginalSaysWhoWroteWhen() throws {
        let shanghai = try #require(TimeZone(identifier: "Asia/Shanghai"))
        // 3 May 2026, 03:09 UTC
        let message = mail(from: chen, html: "<p>你好</p><script>x()</script>", date: 1_777_777_740_000)
        let quote = try #require(ReplyQuote(of: message, language: "zh-Hans", timeZone: shanghai))
        #expect(quote.attribution.contains("2026年5月3日 11:09") && quote.attribution.contains("陈禾 <chenhe@qichuan.example>"))
        #expect(quote.html == "<p>你好</p>" && quote.text == "你好")
        #expect(quote.plainText == quote.attribution + "\n> 你好")
        #expect(ReplyQuote(of: mail(from: chen)) == nil)
    }

    @Test func theOriginalComesBackFromADraft() throws {
        let quote = try #require(ReplyQuote(of: mail(from: chen, html: "<p>一 <b>二</b></p><blockquote><p>更早</p></blockquote>", date: 1_777_777_740_000)))
        let original = KeptOriginal(quote)
        let body = ComposeBody(html: ComposeBody(text: RichText(plain: "好"), signature: "沈予安", original: original).html)
        #expect(body.original?.html == quote.block)
        #expect(body.original?.title == quote.attribution)
        #expect(body.signature == "沈予安" && body.text.plainText == "好")
    }

    @Test func aPlainMailIsQuotedLineByLine() throws {
        let quote = try #require(ReplyQuote(of: mail(from: chen, text: "一\n\n二 <三>\n")))
        #expect(quote.html.contains("二 &lt;三&gt;"))
        #expect(quote.plainText.hasSuffix("> 一\n>\n> 二 <三>"))
        #expect(KeptOriginal(quote).asText.plainText.contains("二 <三>"))
    }

    @Test(arguments: [
        ("zh-Hans", "2026年5月3日 21:05"), ("zh-Hant", "2026年5月3日 晚上09:05"), ("ja", "2026年5月3日 21:05"), ("en", "May 3, 2026 at 09:05 PM"),
        ("fr", "3 mai 2026 à 21:05"), ("es", "3 may 2026, 21:05"),
    ])
    func datesReadAsUsual(language: String, text: String) throws {
        let zone = try #require(TimeZone(identifier: "UTC"))
        #expect(ReplyQuote.date(Date(timeIntervalSince1970: 1_777_842_300), language: language, timeZone: zone) == text)
    }
}

/// Reading what is typed or pasted into the fields for people.
@MainActor struct ComposeAddressTests {
    @Test(arguments: [
        ("a@example.com", ["a@example.com"]),
        ("a@example.com, b@example.com；c@example.com\nd@example.com", ["a@example.com", "b@example.com", "c@example.com", "d@example.com"]),
        ("a@example.com b@example.com", ["a@example.com", "b@example.com"]),
        ("\"Lin, Mo\" <lin@example.com>", ["lin@example.com"]),
        ("mailto:lin@example.com?subject=x", ["lin@example.com"]),
        ("陈禾", ["陈禾"]),
        ("  ,; ", []),
    ])
    func severalAddressesAtOnce(text: String, addresses: [String]) {
        #expect(AddressRules.parse(text).map(\.email) == addresses)
    }

    @Test func namesComeAlong() {
        #expect(AddressRules.parse("\"Lin, Mo\" <lin@example.com>")[0].name == "Lin, Mo")
        #expect(AddressRules.parse("陈禾 chenhe@qichuan.example")[0].title == "陈禾")
        #expect(Recipient(email: "a@example.com", name: "A@example.com").title == "a@example.com")
    }

    @Test func onlyWholeAddressesCanBeSentTo() {
        for good in ["a@example.com", "a.b+c@mail.example.com", "a@[192.0.2.1]", "Lin <lin@example.com>"] { #expect(AddressRules.isSendable(good)) }
        for bad in ["", "a", "@example.com", "a@", "a@example", "a@example.", "a@.com", "a b@example.com"] { #expect(!AddressRules.isSendable(bad)) }
        #expect(Recipient(email: "a@example").lacksEnding)
        #expect(!Recipient(email: "陈禾").lacksEnding && !Recipient(email: "a@example.com").lacksEnding)
    }

    @Test func aDomainIsCompleted() {
        let domains = ["qichuan.example", "QQ.com", "qichuan.example", "studio.example"]
        #expect(AddressRules.completions(of: "lin@q", domains: domains, limit: 3) == ["lin@qichuan.example", "lin@QQ.com"])
        #expect(AddressRules.completions(of: "lin@", domains: domains, limit: 2) == ["lin@qichuan.example", "lin@QQ.com"])
        #expect(AddressRules.completions(of: "lin@qq.com", domains: domains, limit: 3).isEmpty)
        #expect(AddressRules.completions(of: "lin", domains: domains, limit: 3).isEmpty)
    }
}

/// The look at a message before it goes out.
@MainActor struct ComposeSendCheckTests {
    private func sending(_ address: String, subject: String = "评审", _ text: String = "周五见。", hasAttachments: Bool = false) -> SendCheck.Sending {
        SendCheck.Sending(
            account: "yuan@studio.example", recipients: [Recipient(email: address)], subject: subject, text: text, hasAttachments: hasAttachments)
    }

    private let chen = Recipient(email: "chenhe@qichuan.example", name: "陈禾")

    @Test func anOrdinaryMailJustGoes() {
        #expect(SendCheck.warnings(opened: .init(), sending: sending("chenhe@qichuan.example"), contacts: [chen]).isEmpty)
        #expect(SendCheck.warnings(opened: .init(), sending: sending("someone@else.example"), contacts: [chen]).isEmpty)
    }

    @Test func aSlipAfterTheAtIsNoticed() {
        let written = "chenhe@qichaun.example"
        #expect(SendCheck.warnings(opened: .init(), sending: sending(written), contacts: [chen]) == [.lookalike(written: written, known: chen)])
        // Somebody else at the same firm is no slip.
        #expect(SendCheck.warnings(opened: .init(), sending: sending("lin@qichaun.example"), contacts: [chen]).isEmpty)
    }

    @Test func aMissingFileIsNoticed() {
        #expect(SendCheck.warnings(opened: .init(), sending: sending("a@example.com", "见附件。")) == [.missingAttachment])
        #expect(SendCheck.warnings(opened: .init(), sending: sending("a@example.com", "Please find it Attached", hasAttachments: true)).isEmpty)
    }

    @Test func anEmptySubjectIsNoticed() {
        #expect(SendCheck.warnings(opened: .init(), sending: sending("a@example.com", subject: "  ")) == [.emptySubject])
    }

    @Test func anAnswerFromAnotherMailboxIsNoticed() {
        let opened = SendCheck.Opened(account: "yuan@mail.example", recipients: [chen], isReply: true)
        #expect(SendCheck.warnings(opened: opened, sending: sending(chen.email)) == [.accountChanged(from: "yuan@mail.example", to: "yuan@studio.example")])
        // A new message has nothing to compare with.
        #expect(SendCheck.warnings(opened: .init(account: "yuan@mail.example"), sending: sending(chen.email)).isEmpty)
    }
}
