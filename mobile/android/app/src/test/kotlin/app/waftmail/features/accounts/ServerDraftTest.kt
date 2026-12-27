package app.waftmail.features.accounts

import app.waftmail.core.Pop3Config
import app.waftmail.core.Pop3Security
import app.waftmail.core.ServerConfig
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The servers of a mailbox while they are filled in. */
class ServerDraftTest {
    private val address = "yuan@studio.example"
    private val studio = ServerConfig(
        imapHost = "imap.studio.example", imapPort = 993, imapTls = true, smtpHost = "smtp.studio.example", smtpPort = 587, smtpTls = "starttls",
        needsImapId = true, loginName = "yuan",
    )

    @Test fun openingTheFormChangesNothing() {
        assertEquals(studio, ServerDraft.of(studio).config(address))
        val old = studio.copy(pop3 = Pop3Config("pop.studio.example", 110, Pop3Security.StartTls))
        assertEquals(old, ServerDraft.of(old).config(address))
    }

    @Test fun theAddressNeedsNoNameOfItsOwn() {
        for (name in listOf(" $address ", "")) assertNull(ServerDraft.of(studio).copy(loginName = name).config(address).loginName)
    }

    @Test fun receivingOnlyAsksForNoOutgoingServer() {
        val draft = ServerDraft.of(studio).run { with(smtp.copy(host = " ")) }
        assertEquals(EntryField.Outgoing, draft.missingField)
        val receiving = draft.copy(isReceiveOnly = true)
        assertNull(receiving.missingField)
        val config = receiving.config(address)
        assertTrue(config.receivesOnly)
        assertEquals("" to 0, config.run { smtpHost to smtpPort })
    }

    @Test fun thePortFollowsTheKindOfEncryption() {
        val line = ServerLine(ServerRole.Smtp)
        assertEquals("465", line.port)
        val plain = line.usual(Encryption.StartTls)
        assertEquals("587", plain.port)
        assertTrue(line.isUsualPort && plain.isUsualPort)
        val own = plain.copy(host = "smtp.studio.example", port = "2525")
        assertTrue(own.isComplete)
        assertFalse(own.isUsualPort)
        assertFalse(own.copy(port = "70000").isComplete)
    }

    @Test fun theFirstGapComesFirst() {
        assertEquals(EntryField.Incoming, ServerDraft().missingField)
        val line = ServerLine(ServerRole.Pop3, "pop.studio.example", "")
        val draft = ServerDraft(usesPop3 = true, pop3 = line)
        assertEquals(EntryField.IncomingPort, draft.missingField)
        assertEquals(EntryField.Outgoing, draft.with(line.copy(port = "995")).missingField)
    }

    @Test fun aSearchFillsInWhatItFound() {
        val draft = ServerDraft().filled(found("dns").copy(needsImapId = true))
        assertTrue(!draft.usesPop3 && draft.needsImapId)
        assertEquals("imap.studio.example" to "smtp.studio.example", draft.run { incoming.host to smtp.host })
        val pop = draft.filled(popOnly)
        assertTrue(pop.usesPop3)
        assertEquals(ServerLine(ServerRole.Pop3, "pop.studio.example", "110", Encryption.StartTls), pop.incoming)
    }

    @Test fun theOutgoingServerStandsBesideTheIncomingOne() {
        val hosts = mapOf("imap.studio.example" to "smtp.studio.example", "pop3.studio.example" to "smtp.studio.example", "mail.studio.example" to "mail.studio.example")
        for ((incoming, outgoing) in hosts) assertEquals(outgoing, ServerDraft.usualOutgoingHost(incoming))
    }
}
