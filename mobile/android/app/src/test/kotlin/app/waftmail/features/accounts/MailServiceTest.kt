package app.waftmail.features.accounts

import app.waftmail.core.ProviderKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MailServiceTest {
    private fun match(kind: ProviderKind, domain: String) = MailService.of(kind).betterMatch(domain)?.kind

    @Test fun aCodeMayBePastedInGroups() {
        assertEquals("abcdefghijklmnop", MailService.of(ProviderKind.Gmail).secret.cleaned(" abcd efgh\u00a0ijkl mnop\n"))
        assertEquals("abcdefgh", MailService.of(ProviderKind.Qq).secret.cleaned("abcd efgh"))
    }

    @Test fun thePasswordOfAMailboxKeepsItsSpaces() {
        assertEquals("two words", MailService.Other.secret.cleaned(" two words\n"))
        assertEquals("two words", MailService.of(ProviderKind.ExmailQq).secret.cleaned("two words"))
    }

    @Test fun aServiceIsKnownByItsDomains() {
        assertEquals(ProviderKind.Qq, MailService.owning("vip.qq.com")?.kind)
        assertEquals(ProviderKind.Netease126, MailService.owning("yeah.net")?.kind)
        assertNull(MailService.owning("studio.example"))
    }

    @Test fun sentencesFollowOneAnotherAsTheLanguageSetsThem() {
        assertEquals("邮件会清除。服务器不受影响。", listOf("邮件会清除。", "服务器不受影响。").asOneText(sentenceGap("zh")))
        assertEquals("消去されます。影響しません。", listOf("消去されます。", "影響しません。").asOneText(sentenceGap("ja")))
        // Some translations bring the space along.
        for (language in listOf("en", "fr", "es")) assertEquals("Mail is cleared. The server isn’t affected.", listOf("Mail is cleared. ", "The server isn’t affected.").asOneText(sentenceGap(language)))
    }

    @Test fun anAddressSaysWhereItsMailboxIs() {
        assertEquals(ProviderKind.Netease126, match(ProviderKind.Netease163, "126.com"))
        assertEquals(ProviderKind.Gmail, match(ProviderKind.Qq, "gmail.com"))
        assertEquals(ProviderKind.CustomImap, match(ProviderKind.Netease163, "vip.163.com"))
        assertNull(match(ProviderKind.Qq, "foxmail.com"))
        assertNull(match(ProviderKind.ExmailQq, "studio.example"))
    }

    @Test fun everyServiceSaysHowToGetItsPassword() {
        for (service in MailService.all) if (service.kind != ProviderKind.Outlook) assertTrue("${service.kind}", service.steps.isNotEmpty())
        assertEquals(MailService.all.size, MailService.all.distinctBy { it.kind }.size)
    }

    @Test fun aRangeFromAnotherDeviceStaysAChoice() {
        assertEquals(listOf(30, 90, 365, null), MailRange.choices(null).map { it.days })
        assertEquals(listOf(30, 90, 180, 365, null), MailRange.choices(180).map { it.days })
    }
}
