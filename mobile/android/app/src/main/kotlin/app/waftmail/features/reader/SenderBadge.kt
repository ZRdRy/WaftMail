package app.waftmail.features.reader

import androidx.compose.animation.Crossfade
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.waftmail.R
import app.waftmail.core.AuthMethod
import app.waftmail.core.MessageDetail
import app.waftmail.core.ProviderKind
import app.waftmail.core.SecurityAnalysis
import app.waftmail.core.SenderDomainAuth
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.Icon
import app.waftmail.ui.Motion
import app.waftmail.ui.colors
import app.waftmail.ui.pressable
import app.waftmail.ui.str
import kotlinx.coroutines.delay

/**
 * The mark beside a sender's name: blue once their domain is proven, red or amber when something is wrong
 * with the mail, grey until more is known. Opens the whole check.
 */
@Composable
fun SenderBadge(message: MessageDetail, verdict: SecurityAnalysis?) {
    LaunchedEffect(message.id, verdict?.riskLevel) { SenderProofs.look(message, verdict) }
    val risk = verdict?.riskLevel
    val isProven = SenderProofs.of(message) in listOf(SenderDomainAuth.ProviderDmarcPass, SenderDomainAuth.AlignedDkimPass)
    val (icon, color, name) = when {
        risk == "danger" -> Triple(R.drawable.ic_gpp_maybe, colors.danger, str(R.string.high_phishing_risk))
        risk == "caution" -> Triple(R.drawable.ic_gpp_maybe, colors.amber, str(R.string.review_carefully))
        isProven -> Triple(R.drawable.ic_verified, colors.brand, str(R.string.sender_domain_verified))
        else -> Triple(R.drawable.ic_verified, colors.ink4, str(R.string.sender_identity_unverified))
    }
    Crossfade(
        icon to color,
        Modifier.offset((-5).dp).pressable(scale = 0.85f, label = str(R.string.shows_the_sender_security_check), corner = 10.dp) { app.router.present(SheetRoute.Security(message)) }
            .padding(5.dp).semantics { contentDescription = name },
        Motion.quick(),
    ) { (icon, color) -> Icon(icon, size = 17.dp, tint = color) }
}

/** What the mail code found out about senders while the app runs. A proof stands for one version of a message. */
object SenderProofs {
    private val proofs = mutableStateMapOf<String, SenderDomainAuth>()
    private val asked = HashSet<String>()

    fun of(message: MessageDetail): SenderDomainAuth? = proofs[key(message)]

    /**
     * Only Gmail and Outlook hand out what a proof needs, the original message. It is fetched for
     * suspicious mail, and for other mail when it is small.
     */
    suspend fun look(message: MessageDetail, verdict: SecurityAnalysis?) {
        val account = app.account(message.accountId)
        if (verdict == null || app.isOffline || key(message) in asked || account?.authMethod != AuthMethod.Oauth) return
        if (account.provider != ProviderKind.Gmail && account.provider != ProviderKind.Outlook) return
        if (verdict.riskLevel == "safe" && message.attachments.sumOf { it.size } >= 2 shl 20) return
        // Mail that is only passed by is not worth a request.
        delay(600)
        if (!asked.add(key(message))) return
        runCatching { app.core.verifySender(message.id) }.onSuccess { proofs[key(message)] = it }
    }

    private fun key(message: MessageDetail) = "${message.id}/${message.bodyVersion ?: 0}/${message.from.email}"
}
