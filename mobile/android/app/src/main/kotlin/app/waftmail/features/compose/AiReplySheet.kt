package app.waftmail.features.compose

import androidx.annotation.DrawableRes
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.AiReplyPreset
import app.waftmail.features.compose.rules.ReplyFields
import app.waftmail.features.compose.rules.ReplyFields.Mode
import app.waftmail.features.compose.text.HtmlText
import app.waftmail.stores.Composition
import app.waftmail.stores.Route
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.aiReply
import app.waftmail.stores.app
import app.waftmail.ui.Field
import app.waftmail.ui.FittedSheet
import app.waftmail.ui.Haptic
import app.waftmail.ui.Icon
import app.waftmail.ui.Keys
import app.waftmail.ui.Medium
import app.waftmail.ui.RoundButton
import app.waftmail.ui.Segments
import app.waftmail.ui.Semibold
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.Switch
import app.waftmail.ui.Text
import app.waftmail.ui.WideButton
import app.waftmail.ui.colors
import app.waftmail.ui.displayName
import app.waftmail.ui.pressable
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.str

/** Choosing what an answer should say. The AI then writes it into a new message. */
@Composable
fun AiReplySheet(threadId: String, messageId: String?) = FittedSheet({ Header() }) {
    if (!app.aiEnabled) return@FittedSheet Setup()
    val settings = app.aiReply
    var toneId by rememberSaveable { mutableStateOf(settings.defaultTone) }
    val tone = settings.tones.firstOrNull { it.id == toneId } ?: settings.tones.firstOrNull()
    var answer by remember { mutableStateOf(Answer()) }
    var toAll by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(threadId, messageId) { Answer.of(threadId, messageId)?.let { answer = it } }
    fun write(intent: AiReplyPreset, instruction: String = "") {
        Haptic.tick()
        // The next answer starts with the same tone.
        if (tone != null && tone.id != settings.defaultTone) app.updateSettings { it.copy(aiReply = settings.copy(defaultTone = tone.id)) }
        app.router.compose(Composition.AiReply(threadId, messageId, toAll && answer.hasOthers, intent, tone, instruction))
    }
    Recipient(answer, toAll) { toAll = it }
    if (settings.tones.size > 1) Tones(settings.tones, tone) { toneId = it.id }
    Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 14.dp, bottom = 2.dp), Arrangement.spacedBy(10.dp)) {
        for (pair in settings.quickReplies.chunked(2)) Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            for (preset in pair) Preset(preset, Modifier.weight(1f)) { write(preset) }
            if (pair.size == 1) Box(Modifier.weight(1f))
        }
    }
    Wish { write(AiReplyPreset("custom", "", ""), it) }
}

@Composable
private fun Header() = SheetHeader(str(R.string.ai_reply)) {
    if (app.aiEnabled) RoundButton(R.drawable.ic_tune, str(R.string.quick_reply_settings)) { open(SettingsPage.AiReply) }
}

private fun open(page: SettingsPage) = app.router.push(Route.Settings(page))

@Composable
private fun Setup() = Column(Modifier.padding(start = 16.dp, end = 16.dp, bottom = 16.dp), Arrangement.spacedBy(18.dp), Alignment.CenterHorizontally) {
    Text(
        str(R.string.choose_an_ai_service_and_paste), Modifier.padding(horizontal = 12.dp), 15.sp, color = colors.ink2, align = TextAlign.Center,
        lineSpacing = 3f, isBalanced = true,
    )
    WideButton(str(R.string.set_up)) { open(SettingsPage.Ai) }
}

/** Who the answer would go to. */
private data class Answer(val name: String = "", val hasOthers: Boolean = false) {
    companion object {
        suspend fun of(threadId: String, messageId: String?): Answer? {
            val messages = runCatching { app.core.thread(threadId) }.getOrNull()?.messages ?: return null
            val message = messages.firstOrNull { it.id == messageId } ?: ReplyFields.latest(messages) ?: return null
            val own = app.account(message.accountId)?.email.orEmpty()
            val others = app.accounts.map { it.email }.filter { it != own }
            val reply = ReplyFields.of(message, Mode.Reply, own, others)
            val all = ReplyFields.of(message, Mode.ReplyAll, own, others)
            val first = reply.to.firstOrNull() ?: message.from.email
            val person = messages.flatMap { listOf(it.from) + it.to + it.cc }.firstOrNull { HtmlText.trimmed(it.email).equals(first, ignoreCase = true) }
            return Answer(person?.displayName ?: first, all.to.size + all.cc.size > reply.to.size + reply.cc.size)
        }
    }
}

@Composable
private fun Recipient(answer: Answer, toAll: Boolean, change: (Boolean) -> Unit) = Row(
    Modifier.padding(start = 24.dp, end = 24.dp, bottom = 14.dp).fillMaxWidth().heightIn(min = 31.dp), Arrangement.spacedBy(7.dp), Alignment.CenterVertically,
) {
    Text(str(R.string.reply_to_2), size = 15.sp, color = colors.ink2, lines = 1)
    Text(answer.name, Modifier.weight(1f), 15.sp, Semibold, lines = 1, overflow = TextOverflow.MiddleEllipsis)
    if (answer.hasOthers) {
        Row(
            Modifier.toggleable(toAll, null, null, role = Role.Switch) {
                Haptic.tick()
                change(it)
            },
            Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
        ) {
            Text(str(R.string.reply_all_2), size = 15.sp, color = colors.ink2, lines = 1)
            Switch(toAll)
        }
    }
}

/** Up to four fit side by side. */
@Composable
private fun Tones(tones: List<AiReplyPreset>, tone: AiReplyPreset?, choose: (AiReplyPreset) -> Unit) {
    if (tones.size <= 4) return Segments(tones.map { it.label }, tones.indexOf(tone), Modifier.padding(horizontal = 16.dp).fillMaxWidth()) { choose(tones[it]) }
    val menu = rememberMenu { for (one in tones) item(one.label, isChecked = one == tone) { choose(one) } }
    val name = str(R.string.tone)
    Row(
        Modifier.padding(horizontal = 16.dp).then(menu.anchor).pressable(corner = 18.dp, onClick = menu::open).background(colors.wash2, CircleShape).heightIn(min = 38.dp)
            .padding(start = 16.dp, end = 10.dp).semantics { contentDescription = name },
        Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
    ) {
        Text(tone?.label.orEmpty(), size = 15.sp, weight = Medium, lines = 1)
        Icon(R.drawable.ic_unfold_more, size = 18.dp, tint = colors.ink3)
    }
}

@Composable
private fun Preset(preset: AiReplyPreset, modifier: Modifier, onClick: () -> Unit) = Row(
    modifier.pressable(scale = 0.97f, corner = 22.dp, onClick = onClick).background(colors.sheetCard, RoundedCornerShape(22.dp)).heightIn(min = 66.dp).padding(horizontal = 16.dp, vertical = 10.dp),
    Arrangement.spacedBy(11.dp), Alignment.CenterVertically,
) {
    Icon(icon(preset.id), size = 24.dp, tint = colors.brand)
    Text(preset.label, size = 16.5.sp, weight = Medium, lines = 2)
}

@DrawableRes
private fun icon(preset: String): Int = when (preset) {
    "confirm" -> R.drawable.ic_check_circle
    "followup" -> R.drawable.ic_help
    "thanks" -> R.drawable.ic_favorite
    "decline" -> R.drawable.ic_front_hand
    else -> R.drawable.ic_chat
}

/** The writer's own words for what to say. */
@Composable
private fun Wish(write: (String) -> Unit) {
    val state = rememberTextFieldState()
    val focus = remember { FocusRequester() }
    fun go() {
        val wish = HtmlText.trimmed(state.text.toString())
        if (wish.isEmpty()) focus.requestFocus() else write(wish)
    }
    val name = str(R.string.generate)
    Row(
        Modifier.padding(horizontal = 16.dp, vertical = 12.dp).background(colors.sheetCard, CircleShape).heightIn(min = 50.dp).padding(start = 18.dp, end = 5.dp),
        Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
    ) {
        Field(state, str(R.string.or_say_what_to_write_by), Modifier.weight(1f), 16.5.sp, keyboard = Keys.sentences(ImeAction.Go), focus = focus, inset = 14.dp, onAction = ::go)
        Box(Modifier.pressable(corner = 20.dp, onClick = ::go).background(colors.brand, CircleShape).size(40.dp).semantics { contentDescription = name }, Alignment.Center) {
            Icon(R.drawable.ic_arrow_upward, size = 21.dp, tint = Color.White)
        }
    }
}
