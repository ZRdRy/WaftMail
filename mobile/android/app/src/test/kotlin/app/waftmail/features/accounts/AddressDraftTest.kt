package app.waftmail.features.accounts

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** An address while it is typed into the form of a service. */
class AddressDraftTest {
    private val domains = listOf("qq.com", "foxmail.com", "vip.qq.com")

    @Test fun theServicesDomainStandsBehindTheName() {
        assertEquals("", AddressDraft(domains = domains).address)
        val draft = AddressDraft(" yuan ", domains)
        assertEquals("yuan@qq.com", draft.address)
        assertTrue(draft.isComplete)
        assertEquals("yuan@foxmail.com", draft.at("foxmail.com").address)
    }

    @Test fun aWholeAddressCountsAsItIsTyped() {
        val draft = AddressDraft("yuan@studio.example", domains).settled()
        assertNull(draft.suffix)
        assertEquals("yuan@studio.example", draft.address)
    }

    @Test fun anAddressOfTheServiceShowsInItsTwoPartsOnceTheFieldIsLeft() {
        val draft = AddressDraft("yuan@VIP.qq.com ", domains)
        assertNull(draft.suffix)
        assertEquals("yuan" to "vip.qq.com", draft.settled().run { text to suffix })
    }

    @Test fun anEmptyFieldHasItsUsualDomainBack() {
        val draft = AddressDraft("yuan", domains).writtenOut()
        assertEquals("yuan@" to null, draft.run { text to suffix })
        assertFalse(draft.isComplete)
        assertEquals("qq.com", draft.copy(text = "").settled().suffix)
    }

    @Test fun serversAreOnlyLookedForOnceThereIsADomain() {
        for (typed in listOf("yuan@Studio.Example", " yuan@studio.example. ")) assertEquals(typed, "studio.example", AddressDraft(typed).mailDomain)
        for (typed in listOf("yuan@studio", "yuan", "@studio.example", "a b@studio.example", "yuan@@studio.example")) assertNull(typed, AddressDraft(typed).mailDomain)
    }
}
