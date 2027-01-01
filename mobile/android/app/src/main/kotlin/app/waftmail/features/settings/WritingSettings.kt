package app.waftmail.features.settings

import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.waftmail.R
import app.waftmail.core.Account
import app.waftmail.core.MailboxProfile
import app.waftmail.stores.Prefs
import app.waftmail.stores.Route
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.app
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellList
import app.waftmail.ui.ToggleCell
import app.waftmail.ui.gliding
import app.waftmail.ui.rememberReordering
import app.waftmail.ui.str
import app.waftmail.ui.text
import java.util.UUID

/** Sending, the names and signatures of the mailboxes, and texts to use again. */
@Composable
fun WritingSettings() {
    val page = app.router.memory(Route.Settings(SettingsPage.Writing)) { WritingPage() }
    val list = rememberLazyListState()
    val reordering = rememberReordering(list)
    val senders = app.accounts.filter { it.serverConfig.receiveOnly != true }
    CellList(str(R.string.compose_signatures), list) {
        item(key = "sending") {
            CellGroup(str(R.string.undo_send), str(R.string.after_you_tap_send_waft_waits)) {
                SegmentCell(listOf(0 to str(R.string.off_3), 5 to str(R.string.text_5_seconds), 10 to str(R.string.text_10_seconds)), app.settings.sendDelaySeconds) { seconds ->
                    app.updateSettings { it.copy(sendDelaySeconds = seconds) }
                }
            }
        }
        item(key = "from") {
            CellGroup {
                if (senders.size > 1) {
                    val chosen = app.prefs.defaultFrom.takeIf { id -> senders.any { it.id == id } }
                    ChoiceCell(str(R.string.default_sender), listOf(null to str(R.string.current_mailbox)) + senders.map { it.id to app.name(it) }, chosen) { app.prefs.defaultFrom = it }
                }
                ToggleCell(str(R.string.add_signature_automatically), isOn = app.prefs.addsSignature) { app.prefs.addsSignature = it }
            }
        }
        items(senders.filterNot(app::isLockedOut), { it.id }) { account ->
            val profile = page.of(account)
            LaunchedEffect(account) { profile.follow(account) }
            CellGroup("${app.name(account)} · ${account.email}", modifier = gliding()) {
                TitledField(str(R.string.display_name), profile::name, account.email, FieldKind.Words, onEnd = profile::save)
                TextCell(str(R.string.signature), profile::signature, str(R.string.signature), onEnd = profile::save)
            }
        }
        title(text(R.string.templates))
        entries(templates, reordering)
        note(text(R.string.while_writing_tap_above_the_keyboard))
    }
}

/** As many as the desktop app keeps. */
private val templates = Entries(
    "template", R.string.new_template, R.string.template_text, nameLimit = 24, most = 30, makeId = { UUID.randomUUID().toString() },
    read = { app.prefs.templates.map { Entry(it.id, it.name, it.text) } }, write = { all -> app.prefs.templates = all.map { Prefs.Template(it.id, it.name, it.text) } },
)

private class WritingPage {
    private val profiles = HashMap<String, Profile>()

    fun of(account: Account) = profiles.getOrPut(account.id) { Profile(account) }
}

/** The name others see, and the signature of one mailbox, as they are being written. Kept when editing ends. */
@Stable
private class Profile(private var account: Account) {
    var name by mutableStateOf(shown(account.displayName))
    var signature by mutableStateOf(account.signature)

    /** What was sent last, until the mailbox comes back with it. */
    private var sent: MailboxProfile? = null

    /** The mail code keeps the address in place of an empty name. */
    private fun shown(name: String) = if (name == account.email) "" else name

    private val kept: MailboxProfile
        get() {
            val names = app.settings.accountOrganization?.get(account.id)
            return MailboxProfile(account.displayName, account.signature, names?.alias.orEmpty(), names?.group.orEmpty())
        }

    /** The mailbox was changed elsewhere. What is being written stays. */
    fun follow(latest: Account) {
        val isWritten = name != shown(account.displayName) || signature != account.signature
        account = latest
        if (sent == null && !isWritten) reset()
    }

    private fun reset() {
        name = shown(account.displayName)
        signature = account.signature
    }

    fun save() {
        val before = sent ?: kept
        val words = name to signature
        val after = before.copy(displayName = if (name == shown(before.displayName)) before.displayName else name.trim().ifEmpty { account.email }, signature = signature)
        if (after == before) return
        sent = after
        app.attempt {
            val outcome = runCatching { app.core.editProfile(account.id, before, after) }
            app.reload()
            if (outcome.isFailure || sent == after) {
                sent = null
                app.account(account.id)?.let { account = it }
                // Unless more was written meanwhile.
                if (words == name to signature) reset()
            }
            outcome.getOrThrow()
        }
    }
}
