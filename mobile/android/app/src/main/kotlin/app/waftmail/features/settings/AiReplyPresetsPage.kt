package app.waftmail.features.settings

import androidx.annotation.StringRes
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import app.waftmail.R
import app.waftmail.core.AiReplyPreset
import app.waftmail.core.AiReplySettings
import app.waftmail.stores.aiReply
import app.waftmail.stores.app
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellList
import app.waftmail.ui.colors
import app.waftmail.ui.gliding
import app.waftmail.ui.rememberReordering
import app.waftmail.ui.str
import app.waftmail.ui.text
import java.util.UUID

/** The quick replies and tones the AI offers, and what every reply of it keeps to. */
@Composable
fun AiReplyPresetsPage() {
    val list = rememberLazyListState()
    val reordering = rememberReordering(list)
    val presets = app.aiReply
    // A reply starts with the default while that exists, else with the first.
    val chosen = (presets.tones.firstOrNull { it.id == presets.defaultTone } ?: presets.tones.firstOrNull())?.id
    CellList(str(R.string.ai_reply), list) {
        title(text(R.string.quick_replies))
        entries(quickReplies, reordering, showsTexts = true)
        note(text(R.string.one_tap_in_ai_reply_drafts))
        title(text(R.string.tone))
        entries(tones, reordering, showsTexts = true, chosen) { tone ->
            if (tone.id == chosen) null else Push(R.drawable.ic_check, colors.brand, str(R.string.make_default), leaves = false) { change { it.copy(defaultTone = tone.id) } }
        }
        note(text(R.string.the_last_tone_you_use_becomes))
        item(key = "guidance") {
            CellGroup(str(R.string.always_follow), modifier = gliding()) {
                LongTextCell(str(R.string.always_follow), presets.guidance, str(R.string.for_example_sign_off_as_alex), limit = 1000) { words -> change { it.copy(guidance = words) } }
            }
        }
        if (app.settings.aiReply != null) item(key = "restore") { CellGroup(modifier = gliding()) { ActionCell(str(R.string.restore_defaults), onClick = ::restore) } }
    }
}

private val quickReplies = presets("reply", R.string.add_quick_reply, { it.quickReplies }) { copy(quickReplies = it) }
private val tones = presets("tone", R.string.add_tone, { it.tones }) { copy(tones = it) }

private fun presets(key: String, @StringRes new: Int, read: (AiReplySettings) -> List<AiReplyPreset>, write: AiReplySettings.(List<AiReplyPreset>) -> AiReplySettings) = Entries(
    key, new, R.string.what_the_ai_should_write, nameLimit = 16, textLimit = 500, makeId = { "custom-${UUID.randomUUID().toString().take(8)}" },
    read = { read(app.aiReply).map { Entry(it.id, it.label, it.prompt) } }, write = { all -> change { it.write(all.map { entry -> AiReplyPreset(entry.id, entry.name, entry.text) }) } },
)

private fun change(change: (AiReplySettings) -> AiReplySettings) {
    val before = app.aiReply
    val after = change(before)
    if (after != before) app.updateSettings { it.copy(aiReply = after) }
}

private fun restore() {
    val before = app.settings.aiReply
    app.updateSettings { it.copy(aiReply = null) }
    app.toasts.show(text(R.string.quick_replies_and_tones_restored_to), R.drawable.ic_history) { app.updateSettings { it.copy(aiReply = before) } }
}
