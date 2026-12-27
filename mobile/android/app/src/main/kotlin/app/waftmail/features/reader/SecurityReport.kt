package app.waftmail.features.reader

import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import app.waftmail.R
import app.waftmail.core.AiConfig
import app.waftmail.core.CoreJson
import app.waftmail.core.CoreText
import app.waftmail.core.SecurityAnalysis
import app.waftmail.core.SecurityFinding
import app.waftmail.core.SenderDomainAuth
import app.waftmail.stores.app
import app.waftmail.ui.colors
import app.waftmail.ui.text

/** What the security sheet says about a message, by the desktop app's rules. [auth]: how the sender proved who they are; `null` before that was checked. */
data class SecurityReport(val analysis: SecurityAnalysis, val auth: SenderDomainAuth? = null) {
    enum class Risk(@param:StringRes val title: Int) {
        Safe(R.string.no_obvious_risk), Caution(R.string.review_carefully), Danger(R.string.high_phishing_risk);

        @Composable
        fun color(): Color = when (this) {
            Safe -> colors.positive
            Caution -> colors.amber
            Danger -> colors.danger
        }
    }

    /** One fact about the domain the message comes from. [isGood] is `null` when nobody knows. */
    class Fact(val name: String, @param:StringRes val value: Int, val isGood: Boolean?)

    val risk = when (analysis.riskLevel) {
        "danger" -> Risk.Danger
        "caution" -> Risk.Caution
        else -> Risk.Safe
    }

    /** The findings worth reading, the worst first. */
    val findings: List<SecurityFinding> = analysis.findings.filter { it.severity in Severities }.sortedBy { Severities.indexOf(it.severity) }

    /** The worst of it is about who sent the message, rather than about what is in it. */
    private val isAboutSender = findings.any { it.severity == findings[0].severity && it.category in listOf("sender", "homoglyph", "domain") }

    /** The same in one sentence, for the card above a risky message. */
    @get:StringRes
    val warning: Int
        get() = when {
            risk == Risk.Danger && isAboutSender -> R.string.the_sender_is_most_likely_an
            risk == Risk.Danger -> R.string.it_contains_dangerous_links_or_content
            isAboutSender -> R.string.the_senders_identity_isnt_verified
            else -> R.string.some_of_its_content_needs_checking
        }

    val advice: String
        get() = when (risk) {
            Risk.Danger -> text(R.string.dont_open_links_or_enter_passwords)
            Risk.Caution ->
                if (isAboutSender) text(R.string.the_senders_identity_isnt_verified_dont) else text(R.string.some_of_its_content_needs_checking_2)
            Risk.Safe -> when (auth) {
                SenderDomainAuth.ProviderDmarcPass, SenderDomainAuth.AlignedDkimPass -> text(R.string.the_sender_domain_is_verified, analysis.domainHealth.domain)
                SenderDomainAuth.ProviderDmarcFail -> text(R.string.the_recipient_provider_recorded_a_dmarc)
                SenderDomainAuth.Unknown, null -> text(R.string.nothing_suspicious_found_if_passwords_or)
            }
        }

    val facts: List<Fact>
        get() {
            val health = analysis.domainHealth
            fun fact(name: String, isThere: Boolean?, @StringRes yes: Int) = Fact(name, if (isThere == true) yes else if (isThere == false) R.string.missing else R.string.unknown, isThere)
            return listOf(
                fact("MX", health.hasMx, R.string.ok),
                fact("SPF", health.hasSpf, R.string.set),
                when {
                    !health.dmarcPolicy.isNullOrEmpty() -> Fact("DMARC", if (health.dmarcPolicy == "reject") R.string.strict else R.string.relaxed, true)
                    // Missing only when the lookup succeeded and found nothing.
                    else -> fact("DMARC", if (health.dmarcFound == false) false else null, R.string.set)
                },
            )
        }

    companion object {
        private val Severities = listOf("danger", "warn")

        fun detail(finding: SecurityFinding): String {
            // An attachment's name is the sender's own text; what follows it is the mail code's.
            val colon = finding.detail.lastIndexOf('：')
            if (finding.id == "active-attachment" && colon >= 0 && CoreText.isTranslating) {
                return "${finding.detail.take(colon)}: ${CoreText.localized(finding.detail.drop(colon + 1))}"
            }
            return CoreText.localized(finding.detail)
        }
    }
}

/** The AI services the user agreed to send excerpts of suspicious mail to; each is asked about once. */
object ReviewConsent {
    private const val KEY = "aiReviewConsent"

    suspend fun isGiven(config: AiConfig) = config.autoAnalyzePhishing || name(config) in services()

    suspend fun give(config: AiConfig) {
        val services = services()
        if (name(config) !in services) app.core.setValue(KEY, CoreJson.encodeToString(services + name(config)))
    }

    private suspend fun services(): List<String> = runCatching { CoreJson.decodeFromString<List<String>>(app.core.value(KEY) ?: "[]") }.getOrDefault(emptyList())

    /** Another model at the same address is the same service. */
    private fun name(config: AiConfig) = config.baseUrl.trim().lowercase().trimEnd('/')
}
