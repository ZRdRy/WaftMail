package app.waftmail.features.compose

import app.waftmail.core.MessageDetail
import app.waftmail.core.Participant
import app.waftmail.features.compose.rules.AddressRules
import app.waftmail.features.compose.rules.LinkRules
import app.waftmail.features.compose.rules.Recipient
import app.waftmail.features.compose.rules.ReplyFields
import app.waftmail.features.compose.rules.ReplyFields.Mode
import app.waftmail.features.compose.rules.ReplyFields.Notice
import app.waftmail.features.compose.rules.SendCheck
import app.waftmail.features.compose.rules.SendWarning
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

internal fun person(address: String, name: String = "") = Participant(name, address)

internal fun mail(
    from: Participant, to: List<Participant> = emptyList(), cc: List<Participant> = emptyList(), replyTo: List<Participant>? = emptyList(),
    subject: String = "评审", html: String = "", text: String = "", date: Long = 0, isDraft: Boolean = false,
) = MessageDetail(
    id = "m", threadId = "t", accountId = "a", rfcMessageId = "<1@example.com>", subject = subject, snippet = "", from = from, replyTo = replyTo, to = to, cc = cc,
    bcc = emptyList(), date = date, isUnread = false, isStarred = false, isAnswered = false, isSent = false, isDraft = isDraft, isSpam = false, htmlBody = html,
    textBody = text, trackerCount = 0, trackerVendors = emptyList(), attachments = emptyList(),
)

/** Who an answer goes to, and what it hangs on to. */
class ReplyTest {
    private val chen = person("chenhe@qichuan.example", "陈禾")
    private val me = person("Yuan@Studio.example", "沈予安")
    private val su = person("suli@studio.example", "苏黎")
    private val mine = "yuan@studio.example"

    @Test fun anAnswerGoesToTheSender() {
        val fields = ReplyFields.of(mail(chen, listOf(me, su)), Mode.Reply, mine)
        assertEquals(ReplyFields(listOf("chenhe@qichuan.example"), emptyList(), "Re: 评审", "<1@example.com>", null), fields)
    }

    @Test fun anAnswerToAllLeavesOutTheWritersOwnAddresses() {
        val message = mail(chen, listOf(me, su, person("SULI@studio.example")), listOf(person("yuan.alt@example.com"), person("ops@example.com")))
        val fields = ReplyFields.of(message, Mode.ReplyAll, mine, listOf("Yuan.Alt@example.com"))
        assertEquals(listOf("chenhe@qichuan.example", "suli@studio.example"), fields.to)
        assertEquals(listOf("ops@example.com"), fields.cc)
    }

    @Test fun aReplyAddressComesFirstAndIsMentioned() {
        val fields = ReplyFields.of(mail(chen, listOf(me), replyTo = listOf(person("list@example.com"))), Mode.Reply, mine)
        assertEquals(listOf("list@example.com"), fields.to)
        assertEquals(Notice.Elsewhere("chenhe@qichuan.example", listOf("list@example.com")), fields.notice)
        assertEquals(Notice.Unknown, ReplyFields.of(mail(chen, replyTo = null), Mode.Reply, mine).notice)
    }

    @Test fun onesOwnMailIsContinuedWithThePeopleItWentTo() {
        val fields = ReplyFields.of(mail(me, listOf(chen), replyTo = listOf(me)), Mode.Reply, mine)
        assertEquals(listOf("chenhe@qichuan.example"), fields.to)
        assertNull(fields.notice)
    }

    @Test fun aForwardedMailGoesToNobodyYet() {
        val fields = ReplyFields.of(mail(chen, listOf(me), subject = "Re: 评审"), Mode.Forward, mine)
        assertEquals(ReplyFields(emptyList(), emptyList(), "Fwd: Re: 评审", null, null), fields)
        assertEquals("RE: 评审", ReplyFields.of(mail(chen, subject = "RE: 评审"), Mode.Reply, mine).subject)
    }

    @Test fun draftsAreNotAnswered() {
        assertEquals(su, ReplyFields.latest(listOf(mail(chen), mail(su), mail(me, isDraft = true)))?.from)
    }
}

/** Reading what is typed or pasted into the fields for people. */
class AddressTest {
    @Test fun severalAddressesAtOnce() {
        val cases = mapOf(
            "a@example.com" to listOf("a@example.com"),
            "a@example.com, b@example.com；c@example.com\nd@example.com" to listOf("a@example.com", "b@example.com", "c@example.com", "d@example.com"),
            "a@example.com b@example.com" to listOf("a@example.com", "b@example.com"),
            "\"Lin, Mo\" <lin@example.com>" to listOf("lin@example.com"),
            "mailto:lin@example.com?subject=x" to listOf("lin@example.com"),
            "陈禾" to listOf("陈禾"),
            "  ,; " to emptyList(),
        )
        for ((text, addresses) in cases) assertEquals(addresses, AddressRules.parse(text).map { it.email })
    }

    @Test fun namesComeAlong() {
        assertEquals("Lin, Mo", AddressRules.parse("\"Lin, Mo\" <lin@example.com>")[0].name)
        assertEquals("陈禾", AddressRules.parse("陈禾 chenhe@qichuan.example")[0].title)
        assertEquals("a@example.com", Recipient("a@example.com", "A@example.com").title)
    }

    @Test fun nobodyInOnePieceIsLost() {
        val alice = Recipient("a@example.com", "Alice")
        assertEquals(listOf(alice, Recipient("b@example.com", "Bob")), AddressRules.parse("Alice <a@example.com> Bob <b@example.com>"))
        assertEquals(listOf(alice, Recipient("b@example.com")), AddressRules.parse("Alice <a@example.com> b@example.com"))
        // What else is in brackets is no address.
        assertEquals(listOf("lin@example.com"), AddressRules.parse("Lin <mo> <lin@example.com>").map { it.email })
        assertEquals(listOf("lin@example.com"), AddressRules.parse("lin@example.com <>").map { it.email })
    }

    @Test fun nobodyIsShownUnderTheAddressOfAnother() {
        val fake = AddressRules.parse("\"boss@example.com\" <fake@elsewhere.example>").single()
        assertEquals(Recipient("fake@elsewhere.example"), fake)
        assertEquals("fake@elsewhere.example", fake.title)
        assertEquals("", Recipient("fake@elsewhere.example", "Boss (boss@example.com)").name)
        assertEquals("R&D @ Studio", Recipient("lab@example.com", "R&D @ Studio").name)
    }

    @Test fun aNameThatWasTypedStandsForOnePersonOnly() {
        val su = Recipient("suli@studio.example", "苏黎")
        val boss = Recipient("boss@example.com", "Boss")
        val fake = Recipient("fake@elsewhere.example", "boss@example.com")
        assertEquals(su, AddressRules.known(Recipient("苏黎"), listOf(boss, su)))
        assertEquals(boss, AddressRules.known(Recipient("BOSS@example.com"), listOf(fake, boss)))
        // Nobody has this address, whatever they are called.
        assertNull(AddressRules.known(Recipient("boss@example.com"), listOf(fake)))
        assertNull(AddressRules.known(Recipient("boss@exampl"), listOf(boss)))
        // Two are called that: only the writer knows which one is meant.
        assertNull(AddressRules.known(Recipient("苏黎"), listOf(su, Recipient("suli@example.com", "苏黎"))))
        assertEquals(su, AddressRules.known(Recipient("苏黎"), listOf(su, Recipient("SuLi@studio.example", "苏黎"))))
    }

    @Test fun onlyWholeAddressesCanBeSentTo() {
        for (good in listOf("a@example.com", "a.b+c@mail.example.com", "a@[192.0.2.1]", "Lin <lin@example.com>")) assertTrue(good, AddressRules.isSendable(good))
        for (bad in listOf("", "a", "@example.com", "a@", "a@example", "a@example.", "a@.com", "a b@example.com")) assertFalse(bad, AddressRules.isSendable(bad))
        assertTrue(Recipient("a@example").lacksEnding)
        assertFalse(Recipient("陈禾").lacksEnding || Recipient("a@example.com").lacksEnding)
        // Somebody may still be typing the end of the first.
        assertFalse(AddressRules.isWhole("a@example.c"))
        assertTrue(AddressRules.isWhole("a@example.co"))
    }

    @Test fun aDomainIsCompleted() {
        val domains = listOf("qichuan.example", "QQ.com", "qichuan.example", "studio.example")
        assertEquals(listOf("lin@qichuan.example", "lin@QQ.com"), AddressRules.completions("lin@q", domains, 3))
        assertEquals(listOf("lin@qichuan.example", "lin@QQ.com"), AddressRules.completions("lin@", domains, 2))
        assertTrue(AddressRules.completions("lin@qq.com", domains, 3).isEmpty())
        assertTrue(AddressRules.completions("lin", domains, 3).isEmpty())
    }

    @Test fun aTypedAddressBecomesALink() {
        assertEquals("https://example.com", LinkRules.address(" example.com "))
        assertEquals("https://example.com:8080/a", LinkRules.address("example.com:8080/a"))
        assertEquals("http://example.com", LinkRules.address("http://example.com"))
        assertEquals("mailto:lin@example.com", LinkRules.address("lin@example.com"))
        for (odd in listOf("javascript:alert(1)", "two words", "")) assertNull(LinkRules.address(odd))
    }
}

/** The look at a message before it goes out. */
class SendCheckTest {
    private val chen = Recipient("chenhe@qichuan.example", "陈禾")

    private fun warnings(
        address: String, text: String = "周五见。", subject: String = "评审", hasAttachments: Boolean = false, opened: SendCheck.Opened = SendCheck.Opened(),
        contacts: List<Recipient> = emptyList(),
    ) = SendCheck.warnings(opened, SendCheck.Sending("yuan@studio.example", listOf(Recipient(address)), subject, text, hasAttachments), contacts)

    @Test fun anOrdinaryMailJustGoes() {
        assertTrue(warnings("chenhe@qichuan.example", contacts = listOf(chen)).isEmpty())
        assertTrue(warnings("someone@else.example", contacts = listOf(chen)).isEmpty())
    }

    @Test fun aSlipAfterTheAtIsNoticed() {
        val written = "chenhe@qichaun.example"
        assertEquals(listOf(SendWarning.Lookalike(written, chen)), warnings(written, contacts = listOf(chen)))
        // Somebody else at the same firm is no slip.
        assertTrue(warnings("lin@qichaun.example", contacts = listOf(chen)).isEmpty())
        // In an answer it is: only the people of the conversation are expected there.
        assertEquals(1, warnings("lin@qichaun.example", opened = SendCheck.Opened("yuan@studio.example", listOf(chen), isReply = true)).size)
    }

    @Test fun aMissingFileIsNoticed() {
        assertEquals(listOf(SendWarning.MissingAttachment), warnings("a@example.com", "见附件。"))
        assertTrue(warnings("a@example.com", "Please find it Attached", hasAttachments = true).isEmpty())
    }

    @Test fun anEmptySubjectIsNoticed() {
        assertEquals(listOf(SendWarning.EmptySubject), warnings("a@example.com", subject = "  "))
    }

    @Test fun anAnswerFromAnotherMailboxIsNoticed() {
        val opened = SendCheck.Opened("yuan@mail.example", listOf(chen), isReply = true)
        assertEquals(listOf(SendWarning.AccountChanged("yuan@mail.example", "yuan@studio.example")), warnings(chen.email, opened = opened))
        // A new message has nothing to compare with.
        assertTrue(warnings(chen.email, opened = opened.copy(isReply = false)).isEmpty())
    }
}
