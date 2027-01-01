package app.waftmail.features.settings

import app.waftmail.core.Account
import app.waftmail.core.AuthMethod
import app.waftmail.core.ProviderCapabilities
import app.waftmail.core.ProviderKind
import app.waftmail.core.ServerConfig
import app.waftmail.core.arranged
import app.waftmail.features.compose.message.sender
import org.junit.Assert.assertEquals
import org.junit.Test

private fun mailbox(id: String, added: Long, onlyReceives: Boolean = false, needsReauth: Boolean = false) = Account(
    id = id, email = "$id@example.test", displayName = id, provider = ProviderKind.CustomImap, authMethod = AuthMethod.Password, color = "", signature = "",
    serverConfig = ServerConfig(
        imapHost = "imap.example.test", imapPort = 993, imapTls = true, receiveOnly = onlyReceives, smtpHost = "smtp.example.test", smtpPort = 465, smtpTls = "tls",
        needsImapId = false,
    ),
    capabilities = ProviderCapabilities(
        labels = false, threading = "references", serverSearch = true, drafts = true, sendAs = false, changeStream = "poll", realtime = "idle",
    ),
    needsReauth = needsReauth, unreadCount = 0, createdAt = added,
)

/** The mailboxes in the order the user gives them. */
class AccountOrderTest {
    private val accounts = listOf(mailbox("a", 10), mailbox("b", 20), mailbox("c", 30))

    private fun arranged(order: String) = accounts.arranged(order.split(" "))
    private fun ids(order: String) = arranged(order).joinToString(" ") { it.id }

    @Test
    fun `mailboxes stand in the order given`() {
        assertEquals("c a b", ids("c a b"))
        assertEquals("a b c", ids("a b c"))
    }

    @Test
    fun `a mailbox left out stays at the end`() {
        assertEquals("c a b", ids("c"))
        assertEquals("b a c", ids("gone b"))
        assertEquals("a b c", ids("gone"))
    }

    /** The order is for looking at. A message must not go out from another address because of it. */
    @Test
    fun `new mail goes out from the same mailbox in any order`() {
        for (order in listOf("a b c", "c b a", "b c a")) assertEquals("a", sender(emptyList(), arranged(order)))
        // One that was chosen still comes before it.
        assertEquals("c", sender(listOf(accounts[2]), arranged("b c a")))
    }

    @Test
    fun `the mailbox added first gives way to one that can send`() {
        val later = listOf(mailbox("c", 30), mailbox("b", 20))
        assertEquals("b", sender(emptyList(), later + mailbox("a", 10, onlyReceives = true)))
        assertEquals("b", sender(emptyList(), later + mailbox("a", 10, needsReauth = true)))
        // Nothing else can: that one all the same, and its own message says what is wrong.
        assertEquals("a", sender(emptyList(), listOf(mailbox("a", 10, onlyReceives = true))))
        assertEquals("", sender(emptyList(), emptyList()))
    }
}
