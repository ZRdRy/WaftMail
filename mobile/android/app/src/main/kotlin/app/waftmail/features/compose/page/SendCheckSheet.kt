package app.waftmail.features.compose.page

import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.features.compose.keyboard.Keyboard.Panel
import app.waftmail.features.compose.message.ComposeModel
import app.waftmail.features.compose.message.ComposeModel.Field
import app.waftmail.features.compose.message.deliver
import app.waftmail.features.compose.rules.Recipient
import app.waftmail.features.compose.rules.SendWarning
import app.waftmail.stores.app
import app.waftmail.ui.Avatar
import app.waftmail.ui.FittedSheet
import app.waftmail.ui.Icon
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.Semibold
import app.waftmail.ui.SheetFooter
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.Text
import app.waftmail.ui.WideButton
import app.waftmail.ui.colors
import app.waftmail.ui.plural
import app.waftmail.ui.pressable
import app.waftmail.ui.str
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** More people than this are only counted. */
private const val SHOWN = 5

/** What looks like a slip, all on one sheet, with a way to put each right. */
@Composable
internal fun SendCheckSheet(model: ComposeModel, warnings: List<SendWarning>) = FittedSheet({ SheetHeader(str(R.string.before_you_send)) }) {
    val sheet = LocalSheet.current
    /** Closes the sheet first: what follows happens on the page. */
    fun act(run: suspend () -> Unit) {
        model.goesOnAt = null
        sheet?.close()
        app.scope.launch {
            delay(120)
            run()
        }
    }
    Column(Modifier.padding(start = 22.dp, end = 22.dp, bottom = 4.dp)) {
        for (warning in warnings) when (warning) {
            is SendWarning.Reply -> Doubt(R.drawable.ic_reply, words(warning.notice))
            is SendWarning.AccountChanged -> Doubt(R.drawable.ic_alternate_email, str(R.string.sending_account_changed), str(R.string.they_wrote_to_and_youre_replying, warning.from, warning.to))
            is SendWarning.Lookalike -> {
                val known = warning.known
                val detail = if (known.name.isEmpty()) str(R.string.you_wrote_earlier_mail_was_with, warning.written, known.email) else str(R.string.you_wrote_in_your_contacts_is, warning.written, known.name, known.email)
                Doubt(R.drawable.ic_gpp_maybe, str(R.string.close_to_a_contacts_address_but), detail, str(R.string.use_the_contacts_address)) { act { model.replace(Recipient(warning.written), known) } }
            }
            SendWarning.MissingAttachment -> Doubt(R.drawable.ic_attach_file, str(R.string.mentions_an_attachment_but_has_none), fix = str(R.string.add_one)) { act { model.keyboard.open(Panel.Attachments) } }
            SendWarning.EmptySubject -> Doubt(R.drawable.ic_edit_note, str(R.string.the_subject_is_empty), fix = str(R.string.add_a_subject)) { act { model.focus(Field.Subject) } }
        }
    }
    Recipients(model.everyone)
    SheetFooter { WideButton(str(R.string.send_anyway)) { act { model.deliver() } } }
}

@Composable
private fun Doubt(@DrawableRes icon: Int, title: String, detail: String? = null, fix: String? = null, onFix: () -> Unit = {}) {
    val line = colors.hairline
    Row(
        Modifier.drawBehind { drawLine(line, Offset(0f, size.height), Offset(size.width, size.height), 0.5.dp.toPx()) }.fillMaxWidth().padding(vertical = 11.dp),
        Arrangement.spacedBy(12.dp),
    ) {
        Box(Modifier.width(25.dp), Alignment.Center) { Icon(icon, size = 23.dp, tint = colors.amber) }
        Column(Modifier.weight(1f)) {
            Text(title, size = 16.sp, weight = Semibold)
            if (detail != null) Text(detail, size = 14.sp, color = colors.ink2, lineSpacing = 2f)
            if (fix != null) Text(fix, Modifier.pressable(onClick = onFix).padding(top = 6.dp), 15.sp, color = colors.brandText)
        }
    }
}

@Composable
private fun Recipients(everyone: List<Recipient>) = Column(Modifier.padding(start = 22.dp, end = 22.dp, top = 12.dp, bottom = 10.dp), Arrangement.spacedBy(8.dp)) {
    Text(str(R.string.goes_to), size = 13.sp, color = colors.ink3)
    for (person in everyone.take(SHOWN)) Row(Modifier.semantics(mergeDescendants = true) {}, Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        Avatar(person.name, person.email, size = 24.dp)
        if (person.name.isNotEmpty()) Text(person.name, size = 15.sp, weight = Semibold, lines = 1)
        Text(person.email, Modifier.weight(1f, false), 15.sp, color = colors.ink2, lines = 1, overflow = TextOverflow.MiddleEllipsis)
    }
    if (everyone.size > SHOWN) Text(plural(R.plurals.and_more, everyone.size - SHOWN, everyone.size - SHOWN), size = 14.sp, color = colors.ink3)
}
