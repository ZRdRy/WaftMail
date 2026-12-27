package app.waftmail.features.reader

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.MessageDetail
import app.waftmail.mail.MailBody
import app.waftmail.mail.MailBodyView
import app.waftmail.stores.app
import app.waftmail.stores.continueWriting
import app.waftmail.stores.editAgain
import app.waftmail.stores.sender
import app.waftmail.ui.Avatar
import app.waftmail.ui.CodeChip
import app.waftmail.ui.DateText
import app.waftmail.ui.Icon
import app.waftmail.ui.Motion
import app.waftmail.ui.Notice
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.Unfolding
import app.waftmail.ui.colors
import app.waftmail.ui.displayName
import app.waftmail.ui.orBlankDraft
import app.waftmail.ui.pressable
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.str

/** One message of a conversation: a line while it is folded, else all of it. */
@Composable
fun MessageView(message: MessageDetail, reader: Reader) {
    val conversation = reader.conversation
    if (message.isDraft && conversation.messages.size > 1) {
        // An answer that was begun: it goes on where it was left.
        return Line(message, str(R.string.draft), colors.danger, str(R.string.continue_writing)) { app.continueWriting(message.id) }
    }
    AnimatedContent(
        message.id in conversation.unfolded,
        transitionSpec = { (fadeIn(Motion.standard()) togetherWith fadeOut(Motion.quick())) using SizeTransform { _, _ -> Motion.standard() } },
    ) { isUnfolded ->
        if (isUnfolded) {
            Unfolded(message, reader)
        } else {
            val menu = rememberMenu { messageMenu(message, reader) }
            Line(message, app.sender(message), colors.ink, str(R.string.expand_this_message), menu.anchor, menu::open) { conversation.toggle(message) }
        }
    }
}

@Composable
private fun Line(
    message: MessageDetail, name: String, color: Color, hint: String, modifier: Modifier = Modifier, onLongClick: (() -> Unit)? = null, onClick: () -> Unit,
) = Row(
    modifier.pressable(scale = 0.985f, label = hint, onLongClick = onLongClick, onClick = onClick).fillMaxWidth().padding(vertical = 12.dp),
    Arrangement.spacedBy(11.dp), Alignment.CenterVertically,
) {
    Avatar(message.from.displayName, message.from.email, size = 32.dp)
    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(name, Modifier.weight(1f), 15.sp, Semibold, color, lines = 1)
            if (message.attachments.isNotEmpty()) Icon(R.drawable.ic_attach_file, size = 15.dp, tint = colors.ink3)
            Text(DateText.short(message.date), size = 13.5.sp, color = colors.ink3, lines = 1)
        }
        Text(message.snippet.orBlankDraft.trim().replace(Spaces, " "), size = 14.sp, color = colors.ink3, lines = 1)
    }
}

private val Spaces = Regex("""\s+""")

@Composable
private fun Unfolded(message: MessageDetail, reader: Reader) {
    val conversation = reader.conversation
    val mail = conversation.body(message)
    val translation = conversation.translation(message)
    val verdict = conversation.verdict(message)
    val isLatest = message.id == conversation.latest?.id
    val thread = conversation.summary
    var showsDetails by rememberSaveable(message.id) { mutableStateOf(false) }
    LaunchedEffect(translation, mail.phase) { translation.look() }
    LaunchedEffect(message.id) { conversation.judge(message) }
    LaunchedEffect(translation, mail.pages) { translation.putBack() }
    Column(Modifier.fillMaxWidth().padding(top = 16.dp, bottom = 18.dp)) {
        MessageHeader(
            message, thread.takeIf { isLatest }, verdict, showsDetails, onDetails = { showsDetails = !showsDetails },
            fold = if (conversation.messages.size > 1) ({ conversation.toggle(message) }) else null,
        ) { messageMenu(message, reader) }
        Unfolding(showsDetails) { MessageDetails(message, Modifier.padding(top = 12.dp)) }
        message.localState?.let { DeliveryNote(message, it) }
        message.otpCode?.let { code -> Row(Modifier.padding(top = 13.dp)) { CodeChip(code) {} } }
        val list = reader.list.takeIf { isLatest }
        MessageStrip(mail, verdict, if (list == null || thread == null) null else ({ list.leave(thread, reader) }))
        TranslationBar(translation)
        MailBodyView(mail, Modifier.padding(top = 15.dp), bleed = 10.dp)
        // Below the body, so they wait for it instead of being pushed down by it.
        AnimatedVisibility(mail.isDrawn || mail.phase is MailBody.Phase.Failed, enter = fadeIn(Motion.quick()), exit = fadeOut(Motion.quick())) { AttachmentList(message, mail) }
    }
}

/** A message of the user's own that has not reached its people yet. */
@Composable
private fun DeliveryNote(message: MessageDetail, state: String) {
    val modifier = Modifier.padding(top = 13.dp)
    when (state) {
        "queued" -> Notice(R.drawable.ic_send, str(R.string.pending_delivery), modifier)
        "failed" -> Notice(R.drawable.ic_error, str(R.string.delivery_failed_draft_kept), modifier, true, str(R.string.edit_as_new)) { app.editAgain(message) }
        "uncertain" -> Notice(R.drawable.ic_help, str(R.string.delivery_status_needs_confirmation), modifier, true, str(R.string.edit_as_new)) { app.editAgain(message) }
    }
}
