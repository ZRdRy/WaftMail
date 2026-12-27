package app.waftmail.features.accounts

import app.waftmail.core.AutoconfigResult
import app.waftmail.core.ProviderKind
import app.waftmail.features.accounts.ConnectionIssue.Remedy
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** What the user is told after a search for servers, and whether connecting makes sense then. */
class ServerSearchTest {
    private fun issue(result: AutoconfigResult, receivesOnly: Boolean = false) = ServerSearch.Finished("studio.example", result).issue(receivesOnly)

    @Test fun verifiedServersAreGoodNews() {
        for (source in listOf("autoconfig", "dns", "mx", "probe")) {
            val search = ServerSearch.Finished("studio.example", found(source))
            assertNull(source, search.issue(receivesOnly = false))
            assertNotNull(source, search.confirmation(receivesOnly = false))
            assertTrue(source, search.result.isWorthTrying)
        }
    }

    @Test fun withoutAnOutgoingServerItCanStillReceive() {
        val result = found("dns").copy(smtpVerified = false)
        assertEquals(Remedy.ReceiveOnly, issue(result)?.remedy)
        assertNull(issue(result, receivesOnly = true))
        assertTrue(result.isWorthTrying)
    }

    @Test fun pop3IsEnough() {
        assertNull(issue(popOnly))
        assertTrue(popOnly.isWorthTrying)
    }

    @Test fun aServiceThatLetsNoAppInIsNotTried() {
        for (name in listOf("proton", "tuta", "another")) {
            val result = found("mx").copy(unsupported = name)
            assertEquals(name, Remedy.ChooseAnother, issue(result)?.remedy)
            assertFalse(name, result.isWorthTrying)
        }
    }

    @Test fun noPasswordGoesToAServerThatCannotProveItself() {
        for (problem in listOf("certificate", "outdated")) {
            val result = found("untrusted").copy(tlsProblem = problem)
            assertEquals(problem, Remedy.EditServers, issue(result)?.remedy)
            assertFalse(problem, result.isWorthTrying)
        }
    }

    @Test fun microsoftWantsItsOwnSignIn() {
        val result = found("mx").copy(provider = ProviderKind.Outlook)
        assertEquals(Remedy.SignInWithMicrosoft, issue(result)?.remedy)
        assertFalse(result.isWorthTrying)
    }

    @Test fun aGuessHasToBeChecked() {
        val guess = found("heuristic").copy(found = false, imapVerified = false, smtpVerified = false)
        assertEquals(true, issue(guess)?.concernsServers)
        assertFalse(guess.isWorthTrying)
        val published = found("autoconfig").copy(imapVerified = false, smtpVerified = false)
        assertEquals(Remedy.SearchAgain, issue(published)?.remedy)
        assertTrue(published.isWorthTrying)
    }
}
