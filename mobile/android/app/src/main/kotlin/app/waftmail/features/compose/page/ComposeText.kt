package app.waftmail.features.compose.page

import android.text.format.Formatter
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.hideFromAccessibility
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.MessageDetail
import app.waftmail.core.Participant
import app.waftmail.features.compose.editor.EditorView
import app.waftmail.features.compose.editor.RichTextView
import app.waftmail.features.compose.keyboard.Keyboard.Panel
import app.waftmail.features.compose.message.ComposeFile
import app.waftmail.features.compose.message.ComposeModel
import app.waftmail.features.compose.message.ComposeModel.Field
import app.waftmail.features.compose.message.ComposeModel.OriginalState
import app.waftmail.features.compose.message.ComposeModel.Phase
import app.waftmail.features.compose.message.detach
import app.waftmail.features.compose.message.fetchOriginal
import app.waftmail.features.compose.message.leaveOriginalOut
import app.waftmail.features.compose.message.moveOriginalIntoText
import app.waftmail.features.compose.message.removeOriginal
import app.waftmail.features.compose.text.KeptOriginal
import app.waftmail.features.compose.text.RichText
import app.waftmail.features.compose.text.RichTextReader
import app.waftmail.mail.MailBodyView
import app.waftmail.mail.fileTint
import app.waftmail.stores.app
import app.waftmail.ui.Gap
import app.waftmail.ui.Icon
import app.waftmail.ui.Medium
import app.waftmail.ui.Spinner
import app.waftmail.ui.Text
import app.waftmail.ui.TextButton
import app.waftmail.ui.Unfolding
import app.waftmail.ui.colors
import app.waftmail.ui.fileIcon
import app.waftmail.ui.isInFront
import app.waftmail.ui.pressable
import app.waftmail.ui.str
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

/** The text of the message, and what stands below it: the signature, the files, the original. */
@Composable
fun ComposeText(model: ComposeModel, caret: CaretScroll) {
    val editor = model.editor
    val isWriting = model.drafting.isWriting
    val isInFront = isInFront
    // Nothing is typed there, so the page need not follow it.
    if (model.focus != Field.Body && !isWriting) LaunchedEffect(Unit) { caret.show(null) }
    // A file that is added while the message is written may land below the edge of the page.
    val newest = remember { BringIntoViewRequester() }
    var known by remember { mutableIntStateOf(model.files.size) }
    LaunchedEffect(model.files.size) {
        if (model.files.size > known && (model.focus == Field.Body || model.keyboard.panel != null)) newest.bringIntoView()
        known = model.files.size
    }
    Column(Modifier.padding(horizontal = 20.dp)) {
        Box(Modifier.padding(top = 15.dp, bottom = 6.dp).heightIn(min = 71.dp)) {
            if (editor.isEmpty && !isWriting) Text(str(R.string.write_something), Modifier.padding(top = 2.5.dp).semantics { hideFromAccessibility() }, color = colors.ink4)
            EditorView(editor, caret.words) { field ->
                field.onCaret = caret::show
                field.onTap = model.keyboard::didTapText
                field.isWriting = isWriting
                field.isInFront = isInFront
                // Words are selected to format them, with the panel still there.
                field.showSoftInputOnFocus = model.keyboard.panel != Panel.Format
            }
        }
        if (model.signature.isNotEmpty()) {
            val spoken = str(R.string.signature_2, model.signature)
            Text(
                model.signature, Modifier.padding(top = 4.dp).fillMaxWidth().pointerInput(model) { detectTapGestures { model.typeBelow() } }.semantics { contentDescription = spoken },
                15.5.sp, color = colors.ink3, lineSpacing = 4.5f,
            )
        }
        if (model.files.isNotEmpty()) Files(model, newest)
        Original(model)
        Gap(180.dp)
    }
}

/** A tap below the text goes on at its end. */
internal fun ComposeModel.typeBelow() {
    if (phase != Phase.Ready || editor.isLocked) return
    editor.moveToEnd()
    focus(Field.Body)
}

// Files

/** The files that go with the message. */
@Composable
private fun Files(model: ComposeModel, newest: BringIntoViewRequester) = Column(Modifier.padding(top = 14.dp), Arrangement.spacedBy(8.dp)) {
    for (file in model.files) key(file.id) {
        FileRow(file, if (file == model.files.last()) Modifier.bringIntoViewRequester(newest) else Modifier) { model.detach(file) }
    }
}

@Composable
private fun FileRow(file: ComposeFile, modifier: Modifier, remove: () -> Unit) = Row(
    modifier.background(colors.wash, RoundedCornerShape(20.dp)).padding(start = 11.dp, top = 11.dp, bottom = 11.dp, end = 4.dp),
    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    Box(Modifier.size(40.dp, 48.dp).background(fileTint(file.name, file.mimeType), RoundedCornerShape(10.dp)), Alignment.Center) {
        Icon(fileIcon(file.name, file.mimeType), size = 22.dp, tint = Color.White)
    }
    Column(Modifier.weight(1f).semantics(mergeDescendants = true) {}, Arrangement.spacedBy(1.dp)) {
        Text(file.name, size = 15.5.sp, weight = Medium, lines = 1, overflow = TextOverflow.MiddleEllipsis)
        if (file.size != null) Text(Formatter.formatShortFileSize(app.context, file.size), size = 13.sp, color = colors.ink3, lines = 1)
    }
    if (file.attachment == null) Spinner(20.dp)
    Box(Modifier.pressable(corner = 20.dp, label = str(R.string.remove_named, file.name), onClick = remove).size(40.dp), Alignment.Center) {
        Icon(R.drawable.ic_close, size = 18.dp, tint = colors.ink3, label = str(R.string.remove_named, file.name))
    }
}

// The original

/** The mail that is answered or forwarded. It stays as it is; folded, only a button shows it. */
@Composable
private fun Original(model: ComposeModel) {
    when (val state = model.originalState) {
        OriginalState.Loading -> {
            // It is usually there at once.
            val shown = remember { Animatable(0f) }
            LaunchedEffect(Unit) {
                delay(500)
                shown.animateTo(1f, tween(300))
            }
            Row(Modifier.padding(top = 16.dp).graphicsLayer { alpha = shown.value }, Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
                Spinner(20.dp)
                Text(str(R.string.getting_the_original), size = 14.sp, color = colors.ink3)
            }
        }
        is OriginalState.Failed -> Column(
            Modifier.padding(top = 16.dp).fillMaxWidth().background(colors.amberSoft, RoundedCornerShape(18.dp)).padding(start = 14.dp, end = 14.dp, top = 11.dp, bottom = 4.dp),
        ) {
            Text(str(R.string.couldnt_get_the_original, state.reason), size = 14.sp)
            Choices(str(R.string.retry) to model::fetchOriginal, str(R.string.leave_it_out) to model::leaveOriginalOut)
        }
        OriginalState.Settled -> model.original?.let { Quote(model, it) }
    }
}

@Composable
private fun Choices(vararg choices: Pair<String, () -> Unit>) = Row(Modifier.padding(top = 2.dp), Arrangement.spacedBy(6.dp)) {
    for ((name, run) in choices) TextButton(name, size = 14.5f, onClick = run)
}

@Composable
private fun Quote(model: ComposeModel, original: KeptOriginal) {
    var isOpen by remember { mutableStateOf(false) }
    // Once it was opened it stays ready.
    var wasOpen by remember { mutableStateOf(false) }
    val state = if (isOpen) str(R.string.expanded) else str(R.string.collapsed)
    Column(Modifier.padding(top = 16.dp)) {
        Box(
            Modifier.pressable(label = str(R.string.quote), corner = 13.dp) {
                isOpen = !isOpen
                wasOpen = true
            }.background(colors.wash2, CircleShape).size(44.dp, 26.dp).semantics { stateDescription = state },
            Alignment.Center,
        ) { Icon(R.drawable.ic_more_horiz, size = 20.dp, tint = if (isOpen) colors.brandText else colors.ink2, label = str(R.string.quote)) }
        if (wasOpen) Unfolding(isOpen) { Opened(model, original) }
    }
}

@Composable
private fun Opened(model: ComposeModel, original: KeptOriginal) = Column(Modifier.padding(top = 12.dp)) {
    val line = colors.hairline
    Column(
        Modifier.drawBehind { drawRoundRect(line, size = Size(2.5.dp.toPx(), size.height), cornerRadius = CornerRadius(1.25.dp.toPx())) }.padding(start = 13.dp),
        Arrangement.spacedBy(6.dp),
    ) {
        if (original.title.isNotEmpty()) Text(original.title, size = 13.sp, color = colors.ink3)
        QuotedMail(original, model.answered)
    }
    Choices(str(R.string.edit_inline) to model::moveOriginalIntoText, str(R.string.remove_quote) to model::removeOriginal)
}

/** The original as it was written, a little smaller. A designed mail looks as it does in the reader. */
@Composable
private fun QuotedMail(original: KeptOriginal, answered: MessageDetail?) {
    val text by produceState<RichText?>(null, original) {
        value = withContext(Dispatchers.Default) { RichTextReader.read(original.content).trimmedEnd }
    }
    val words = text ?: return Gap(23.dp)
    val isDesigned = remember(words) { words.lines.any { line -> !line.style.kind.isText || line.spans.any { it.html != null } } }
    if (isDesigned) MailBodyView(answered ?: remember(original) { quoted(original.content) }, ground = composePaper) else RichTextView(words, zoom = 15f / 17, isQuiet = true)
}

/** HTML that is not a mail of its own, for the view that shows mail. */
private fun quoted(html: String) = MessageDetail(
    id = "quoted:${html.hashCode()}", threadId = "", accountId = "", rfcMessageId = "", subject = "", snippet = "", from = Participant("", ""), to = emptyList(),
    cc = emptyList(), bcc = emptyList(), date = 0, isUnread = false, isStarred = false, isAnswered = false, isSent = false, isDraft = false, isSpam = false,
    htmlBody = html, textBody = "", trackerCount = 0, trackerVendors = emptyList(), attachments = emptyList(),
)
