package app.waftmail.features.reader

import androidx.annotation.DrawableRes
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.MessageDetail
import app.waftmail.core.SecurityAnalysis
import app.waftmail.mail.Languages
import app.waftmail.mail.MailBody
import app.waftmail.mail.MailTranslation
import app.waftmail.mail.MailWebView
import app.waftmail.stores.Route
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.Bold
import app.waftmail.ui.Icon
import app.waftmail.ui.LocalPage
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.TextButton
import app.waftmail.ui.colors
import app.waftmail.ui.displayName
import app.waftmail.ui.plural
import app.waftmail.ui.pressable
import app.waftmail.ui.str
import app.waftmail.ui.text
import kotlinx.coroutines.delay

/**
 * The line above a body: what was kept out of the mail, and the way off its mailing list. [unsubscribe] is
 * set on the latest message, if its list can be left.
 */
@Composable
fun MessageStrip(mail: MailBody, verdict: SecurityAnalysis?, unsubscribe: (() -> Unit)?) {
    if (mail.phase != MailBody.Phase.Ready) return
    val content = mail.content
    val isBlocked = content.remotePictures > 0 && !mail.showsPictures
    val hasTrackers = content.trackers > 0 && app.settings.blockTrackers
    if (!isBlocked && !mail.wasAsked && !hasTrackers && unsubscribe == null) return
    // Its buttons are larger than their words, for the finger.
    Row(Modifier.padding(top = 5.dp).heightIn(min = 34.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        when {
            isBlocked -> {
                Fact(R.drawable.ic_visibility_off, str(R.string.remote_images_blocked, content.remotePictures))
                if (unsubscribe == null) Spacer(Modifier.weight(1f))
                TextButton(str(R.string.show), weight = Semibold, onClick = mail::showPictures)
            }
            mail.wasAsked -> {
                Fact(R.drawable.ic_image, str(R.string.images_shown))
                if (unsubscribe == null) Spacer(Modifier.weight(1f))
                // Junk and forged mail never gets a standing permission.
                if (!mail.message.isSpam && !mail.isTrusted && verdict?.riskLevel != "danger") {
                    TextButton(str(R.string.always_show), weight = Semibold) { trustSender(mail) }
                }
            }
            hasTrackers -> Fact(R.drawable.ic_verified_user, plural(R.plurals.tracking_pixels_blocked, content.trackers, content.trackers))
        }
        if (unsubscribe != null) {
            Spacer(Modifier.weight(1f))
            TextButton(str(R.string.unsubscribe), weight = Semibold, onClick = unsubscribe)
        }
    }
}

@Composable
private fun RowScope.Fact(@DrawableRes icon: Int, text: String) = Row(Modifier.weight(1000f, false), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
    Icon(icon, size = 17.dp, tint = colors.ink3)
    Text(text, size = 13.5.sp, color = colors.ink2)
}

private fun trustSender(mail: MailBody) {
    val sender = mail.message.from
    app.attempt {
        app.core.allowImageSender(sender.email)
        mail.trust()
        app.toasts.show(text(R.string.images_from_will_be_shown, sender.displayName), R.drawable.ic_image)
    }
}

/** Offers the translation of mail in another language, and the way back. */
@Composable
fun TranslationBar(translation: MailTranslation) {
    val language = Languages.name(translation.language) ?: return
    val state = translation.state
    val letter = LocalPage.current as? Route.Letter
    fun compare() = letter?.let { app.router.present(SheetRoute.Bilingual(it.ref, translation.mail.message.id)) } ?: Unit
    Layout(
        contents = listOf({
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(R.drawable.ic_translate, size = 18.dp, tint = colors.brand)
                val words = when (state) {
                    MailTranslation.State.Original -> str(R.string.this_message_is_in, language)
                    MailTranslation.State.Working -> str(R.string.translating)
                    is MailTranslation.State.Translated -> str(R.string.translated_from, language, state.service)
                }
                Text(words, size = 13.5.sp)
            }
        }, {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                // Both languages beside each other, for which there have to be two pages.
                if (letter != null && app.router.isSideBySide) {
                    // That page draws the mail twice, and should not be waited for.
                    LaunchedEffect(Unit) {
                        delay(1_200)
                        MailWebView.prepareSpare(2)
                    }
                    Capsule(str(R.string.side_by_side), isQuiet = true, onClick = ::compare)
                }
                when (state) {
                    MailTranslation.State.Original -> Capsule(str(R.string.translate), onClick = translation::translate)
                    MailTranslation.State.Working -> Capsule(str(R.string.stop), onClick = translation::showOriginal)
                    is MailTranslation.State.Translated -> Capsule(str(R.string.show_original), onClick = translation::showOriginal)
                }
            }
        }),
        Modifier.padding(top = 13.dp).fillMaxWidth().background(colors.brandSoft, RoundedCornerShape(16.dp)).padding(start = 14.dp, end = 10.dp, top = 9.dp, bottom = 9.dp),
    ) { (words, buttons), constraints ->
        val width = constraints.maxWidth
        val gap = 8.dp.roundToPx()
        val right = buttons.first().measure(Constraints(maxWidth = width))
        val free = maxOf(0, width - right.width - gap)
        // Two lines of words stand beside the buttons. Those that need more stand above them.
        val isBeside = words.first().maxIntrinsicWidth(Constraints.Infinity) < free * 1.8f
        val left = words.first().measure(Constraints(maxWidth = if (isBeside) free else width))
        val height = if (isBeside) maxOf(left.height, right.height) else left.height + gap + right.height
        layout(width, height) {
            left.place(0, if (isBeside) (height - left.height) / 2 else 0)
            right.place(width - right.width, if (isBeside) (height - right.height) / 2 else height - right.height)
        }
    }
    OnScene("bilingual", "bilingual-letter") { compare() }
    OnScene("lars", "trans-in-mail") { translation.translate() }
}

@Composable
private fun Capsule(title: String, isQuiet: Boolean = false, onClick: () -> Unit) = Box(
    Modifier.pressable(corner = 16.dp, onClick = onClick).background(if (isQuiet) colors.card.copy(alpha = 0.8f) else colors.brand, CircleShape).height(32.dp).padding(horizontal = 14.dp),
    Alignment.Center,
) { Text(title, size = 14.sp, weight = Semibold, color = if (isQuiet) colors.brandText else Color.White, lines = 1) }

/** What the mail code thinks is wrong with the conversation, at its top. */
@Composable
fun RiskCard(message: MessageDetail, report: SecurityReport, markAsSpam: () -> Unit) {
    val color = report.risk.color()
    Column(
        Modifier.padding(top = 14.dp, bottom = 2.dp).fillMaxWidth()
            .background(if (report.risk == SecurityReport.Risk.Danger) colors.dangerSoft else colors.amberSoft, RoundedCornerShape(24.dp))
            .padding(start = 16.dp, end = 16.dp, top = 15.dp, bottom = 14.dp),
        Arrangement.spacedBy(13.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Icon(R.drawable.ic_gpp_maybe, size = 29.dp, tint = color)
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(str(report.risk.title), Modifier.semantics { heading() }, 16.5.sp, Bold, color)
                Text(str(report.warning), size = 14.5.sp, lineSpacing = 1.5f)
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            CardButton(str(R.string.view_details), colors.card.copy(alpha = 0.88f), colors.ink) { app.router.present(SheetRoute.Security(message)) }
            if (!message.isSpam) CardButton(str(R.string.move_to_spam), colors.danger, colors.pick(0xffffffff, 0xff2a0708), markAsSpam)
        }
    }
}

@Composable
private fun RowScope.CardButton(title: String, ground: Color, color: Color, onClick: () -> Unit) = Box(
    Modifier.weight(1f).pressable(scale = 0.97f, corner = 21.dp, onClick = onClick).background(ground, CircleShape).heightIn(min = 42.dp).padding(horizontal = 12.dp, vertical = 8.dp),
    Alignment.Center,
) { Text(title, size = 15.sp, weight = Semibold, color = color, align = TextAlign.Center) }
