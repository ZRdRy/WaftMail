package app.waftmail.features.accounts

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.remember
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import app.waftmail.R
import app.waftmail.core.Account
import app.waftmail.core.MailboxProfile
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.CellGroup
import app.waftmail.ui.FieldCell
import app.waftmail.ui.FittedSheet
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.RequestSoon
import app.waftmail.ui.SheetFooter
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.WideButton
import app.waftmail.ui.str
import app.waftmail.ui.text

/** What is typed about a mailbox. It is saved as soon as typing ends. */
@Stable
private class Identity(private var account: Account) {
    val name = TextFieldState()
    val sender = TextFieldState()
    private var shown: MailboxProfile? = null

    /** What was saved last, until the mailbox comes back with it. */
    private var sent: MailboxProfile? = null

    /** Takes over how the mailbox is now. A name that is being typed stays as it is. */
    fun show(account: Account, typedIn: EntryField?) {
        this.account = account
        val saved = account.profile
        if (saved == shown) return
        if (typedIn != EntryField.MailboxName || shown?.alias != saved.alias) name.words = saved.alias
        if (typedIn != EntryField.SenderName || shown?.displayName != saved.displayName) sender.words = saved.displayName
        shown = saved
        sent = null
    }

    fun save(group: String? = null) {
        if (shown == null) return
        val before = sent ?: account.profile
        val after = before.copy(
            alias = tidy(name.words, 60), displayName = tidy(sender.words, 200), group = if (group == null) before.group else tidy(group, 40),
        )
        if (after == before) return
        sent = after
        app.attempt {
            try {
                app.core.editProfile(account.id, stored(before), stored(after))
            } catch (error: Exception) {
                sent = null
                name.words = account.profile.alias
                sender.words = account.profile.displayName
                throw error
            }
            app.reload()
        }
    }

    /** The mail code keeps the address in place of an empty sender name. */
    private fun stored(profile: MailboxProfile): MailboxProfile =
        if (profile.displayName.isEmpty() && account.displayName.isNotEmpty()) profile.copy(displayName = account.email) else profile

    private fun tidy(typed: String, longest: Int): String = typed.trim().let { if (it.codePointCount(0, it.length) <= longest) it else it.substring(0, it.offsetByCodePoints(0, longest)) }
}

private val Account.profile: MailboxProfile
    get() {
        val place = app.settings.accountOrganization?.get(id)
        return MailboxProfile(if (displayName == email) "" else displayName, signature, place?.alias.orEmpty(), place?.group.orEmpty())
    }

/** What the mailbox is called here, who its mail comes from, and the group it stands in. */
@Composable
fun IdentityGroup(account: Account) {
    val saved = account.profile
    val identity = remember { Identity(account) }
    val focus = rememberEntryFocus { identity.save() }
    LaunchedEffect(account, saved) { identity.show(account, focus.current) }
    DisposableEffect(identity) { onDispose { identity.save() } }
    CellGroup(str(R.string.identity)) {
        EntryTextCell(
            str(R.string.name), identity.name, account.displayName.ifEmpty { account.email }, EntryField.MailboxName, focus, EntryKind.Name, ImeAction.Done,
        ) { focus.goTo(null) }
        EntryTextCell(str(R.string.from), identity.sender, str(R.string.name_recipients_see), EntryField.SenderName, focus, EntryKind.Name, ImeAction.Done) { focus.goTo(null) }
        MenuCell(str(R.string.group), saved.group.ifEmpty { str(R.string.no_group) }) {
            item(text(R.string.no_group), isChecked = saved.group.isEmpty()) { identity.save("") }
            for (group in groups(saved.group)) item(group, isChecked = group == saved.group) { identity.save(group) }
            line()
            item(text(R.string.new_group), R.drawable.ic_add) { app.router.present(SheetRoute.Own("new group") { NewGroupSheet(identity::save) }) }
        }
    }
}

/** Those in use, and two that most people want. */
private fun groups(current: String): List<String> {
    val usual = listOf(text(R.string.personal), text(R.string.work))
    val used = app.settings.accountOrganization.orEmpty().values.map { it.group } + current
    return usual + (used.toSet() - usual.toSet() - "").sorted()
}

@Composable
private fun NewGroupSheet(onDone: (String) -> Unit) {
    val sheet = LocalSheet.current
    val name = remember { TextFieldState() }
    val focus = remember { FocusRequester() }
    fun finish() {
        if (name.text.isNotBlank()) onDone(name.words)
        sheet?.close()
    }
    focus.RequestSoon()
    FittedSheet({ SheetHeader(str(R.string.new_group_2)) }, { SheetFooter { WideButton(str(R.string.done), isEnabled = name.text.isNotBlank(), onClick = ::finish) } }) {
        CellGroup(footer = str(R.string.mailboxes_in_the_same_group_are), bottom = 12.dp) { FieldCell(name, str(R.string.name), keyboard = EntryKind.Name.keys(ImeAction.Done), focus = focus, onAction = ::finish) }
    }
}
