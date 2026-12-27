package app.waftmail.features.accounts

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.Account
import app.waftmail.core.AuthMethod
import app.waftmail.core.CoreText
import app.waftmail.core.ProviderKind
import app.waftmail.stores.AppModel
import app.waftmail.stores.MailList
import app.waftmail.stores.Question
import app.waftmail.stores.Route
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.Cell
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellPage
import app.waftmail.ui.CellValue
import app.waftmail.ui.DateText
import app.waftmail.ui.Mark
import app.waftmail.ui.Selectable
import app.waftmail.ui.Semibold
import app.waftmail.ui.Spinner
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.pluralText
import app.waftmail.ui.str
import app.waftmail.ui.text
import kotlinx.coroutines.delay

/** Settings › one mailbox: how it is called, what is kept of it, its servers, and removing it. */
@Composable
fun AccountPage(id: String) {
    // The page stays as it is while it leaves with its mailbox.
    val account = rememberLast(app.account(id))
    // It may have been removed while another page was in front of this one.
    LaunchedEffect(app.phase) { if (app.phase == AppModel.Phase.Ready && app.account(id) == null) app.router.close(Route.Account(id)) }
    if (account == null) return Box(Modifier.fillMaxSize().background(colors.group))
    SharedLabels {
        CellPage(app.name(account), beside = {
            MailGroup(account)
            ServerGroup(account)
            StorageGroup(account)
            RemovalGroup(account)
        }) {
            AccountHead(account)
            ReceivingGroup(account)
            // Seldom there, and then it is what the user came for.
            ReviewGroup(account)
            IdentityGroup(account)
        }
    }
}

/** How mail comes and goes, for whoever knows the words. */
val Account.connection: Phrase
    get() {
        if (authMethod == AuthMethod.Oauth) return Phrase(R.string.sign_in, MailService.of(provider).webAccount)
        val incoming = if (serverConfig.pop3 == null) "IMAP" else "POP3"
        return if (serverConfig.receivesOnly) Phrase(R.string.connection_receive_only, incoming) else Phrase.of("$incoming + SMTP")
    }

@Composable
private fun AccountHead(account: Account) = CellGroup {
    Column(Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 22.dp, bottom = 20.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        LogoTile(account.provider, Modifier.padding(bottom = 13.dp), account.email, 58.dp, isRaised = false)
        Selectable { Text(account.email, size = 19.sp, weight = Semibold, lines = 1, overflow = TextOverflow.MiddleEllipsis) }
        val connection = str(account.connection)
        Text(
            if (account.provider == ProviderKind.CustomImap) connection else "${str(MailService.of(account.provider).title)} · $connection",
            Modifier.padding(top = 6.dp), 14.sp, color = colors.ink3, align = TextAlign.Center,
        )
    }
}

/** When mail last came in, or what keeps it from coming. */
@Composable
private fun ReceivingGroup(account: Account) {
    if (app.isLockedOut(account)) {
        val isWeb = account.authMethod == AuthMethod.Oauth
        return CellGroup(footer = if (isWeb) str(R.string.the_sign_in_has_expired_once) else str(R.string.the_password_or_app_password_may)) {
            Cell(if (isWeb) str(R.string.sign_in_again_2) else str(R.string.update_password_2), color = colors.brandText, onClick = { app.router.present(SheetRoute.FixAccount(account.id)) })
        }
    }
    val status = app.syncStatuses[account.id]
    val isReceiving = status?.state == "syncing" || status?.state == "writing"
    val last = account.lastSyncedAt
    val progress = status?.progress?.takeIf { it.total > 0 }
    CellGroup {
        Cell(str(R.string.last_checked)) {
            CellValue(
                when {
                    isReceiving && progress != null -> str(R.string.receiving, progress.completed, progress.total)
                    isReceiving -> str(R.string.checking_mail)
                    last == null -> str(R.string.not_yet)
                    System.currentTimeMillis() - last < 60_000 -> str(R.string.just_now)
                    else -> DateText.full(last)
                },
                Mark.None, 240.dp,
            )
        }
        if (status != null && !status.needsReview && (status.state == "error" || status.state == "retrying") && status.detail.isNotEmpty()) {
            Text(CoreText.localized(status.detail), Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp), 14.sp, color = colors.amber)
        }
        Cell(str(R.string.check_mail_now), color = if (isReceiving) colors.ink4 else colors.brandText, isEnabled = !isReceiving, onClick = { receive(account) })
    }
}

private fun receive(account: Account) = app.attempt {
    val count = app.core.sync(account.id)
    app.reload()
    app.mailChanged()
    val name = app.name(account)
    app.toasts.show(if (count > 0) pluralText(R.plurals.new_messages, count, name, count) else text(R.string.up_to_date, name), R.drawable.ic_refresh)
}

/** How far back mail is kept, which is one choice for all mailboxes, and whether this one sends. */
@Composable
private fun MailGroup(account: Account) {
    val range = MailRange(app.settings.syncWindowDays)
    CellGroup(str(R.string.mail), if (app.accounts.size > 1) str(R.string.this_applies_to_all_mailboxes_mail) else str(R.string.mail_already_downloaded_is_kept)) {
        MenuCell(str(R.string.mail_to_keep), str(range.title)) {
            for (choice in MailRange.choices(range.days)) item(text(choice.title), isChecked = choice == range) { keep(choice) }
        }
        if (account.authMethod == AuthMethod.Password) ReceiveOnlyCell(account)
    }
}

private fun keep(range: MailRange) {
    val before = app.settings.syncWindowDays
    if (range.days == before) return
    app.updateSettings { it.copy(syncWindowDays = range.days) }
    // A longer range has older mail to fetch, now rather than at the next sync.
    if ((range.days ?: Int.MAX_VALUE) > (before ?: Int.MAX_VALUE)) app.attempt { app.core.sync() }
}

/** Removing the mailbox from this phone, once it is clear what goes with it. */
@Composable
private fun RemovalGroup(account: Account) {
    // A sync that is running has to come to its end first.
    var isRemoving by remember { mutableStateOf(false) }
    fun remove() {
        isRemoving = true
        app.attempt {
            try {
                account.remove()
            } finally {
                isRemoving = false
            }
        }
    }
    CellGroup {
        Cell(if (isRemoving) str(R.string.removing) else str(R.string.remove_this_mailbox), color = colors.danger, isEnabled = !isRemoving, onClick = {
            app.attempt {
                val lost = app.core.removalCounts(account.id)
                app.toasts.ask(Question(text(R.string.remove_question, app.name(account)), removalWarning(lost), text(R.string.remove_2), isDestructive = true, run = ::remove))
            }
        }) { if (isRemoving) Spinner(20.dp, colors.ink3) }
    }
}

/** [lost]: how many drafts, messages waiting to go out and changes the server does not know of yet go with it. */
private fun removalWarning(lost: List<Int>): String {
    val (drafts, waiting, changes) = List(3) { lost.getOrElse(it) { 0 } }
    return listOfNotNull(
        if (drafts > 0) pluralText(R.plurals.this_clears_the_mail_drafts_and, drafts, drafts) else text(R.string.this_clears_the_mail_and_the),
        if (waiting > 0) pluralText(R.plurals.messages_waiting_to_be_sent_will, waiting, waiting) else null,
        if (changes > 0) pluralText(R.plurals.changes_not_yet_synced_to_the, changes, changes) else null,
        text(R.string.mail_on_the_server_isnt_affected),
    ).asOneText()
}

private suspend fun Account.remove() {
    val name = app.name(this)
    val isLast = app.accounts.size == 1
    app.core.removeAccount(id)
    if (!isLast) app.router.close(Route.Account(id))
    app.prefs.notifyScopes -= id
    if (app.prefs.defaultFrom == id) app.prefs.defaultFrom = null
    app.reload()
    app.mailChanged()
    if (!isLast) return app.toasts.show(text(R.string.removed, name), R.drawable.ic_delete)
    // The welcome page comes down over this one, and says enough.
    delay(1_000)
    app.router.show(listOf(Route.Mails(MailList.Inbox)))
}
