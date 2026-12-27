package app.waftmail.features.mailbox

import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import app.waftmail.R
import app.waftmail.core.Account
import app.waftmail.core.AuthMethod
import app.waftmail.core.CoreText
import app.waftmail.core.SyncStatusPayload
import app.waftmail.stores.Route
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.DateText
import app.waftmail.ui.Notice
import app.waftmail.ui.Unfolding
import app.waftmail.ui.pluralText
import app.waftmail.ui.str
import app.waftmail.ui.text
import kotlinx.coroutines.delay

/** Of the mailboxes that are on show. */
private val shownAccounts: List<Account> get() = app.accounts.filter { app.scoped == null || it.id == app.scoped }

/** How receiving mail is going, in a few words. */
fun syncState(now: Long, pull: PullToFetch? = null): String {
    if (pull?.phase == PullToFetch.Phase.Fetching) return text(R.string.checking_mail)
    when (val outcome = pull?.outcome) {
        is PullToFetch.Outcome.Received -> return pluralText(R.plurals.new_messages_2, outcome.count, outcome.count)
        PullToFetch.Outcome.NothingNew -> return text(R.string.no_new_mail)
        PullToFetch.Outcome.Offline -> return text(R.string.offline)
        PullToFetch.Outcome.Failed -> return text(R.string.couldnt_check_try_later)
        null -> {}
    }
    if (app.isOffline) return text(R.string.offline)
    val accounts = shownAccounts
    val running = accounts.mapNotNull { app.syncStatuses[it.id] }.filter { it.state == "syncing" }
    if (running.isNotEmpty()) {
        // Only a long wait is worth numbers, such as the first one of a mailbox.
        val long = running.mapNotNull { it.progress }.firstOrNull { it.total - it.completed >= 100 } ?: return text(R.string.checking_mail)
        return text(R.string.receiving, long.completed, long.total)
    }
    val healthy = accounts.filter { !app.isLockedOut(it) && app.syncStatuses[it.id]?.state != "error" }
    val oldest = healthy.ifEmpty { accounts }.minOfOrNull { it.lastSyncedAt ?: 0 } ?: 0
    return if (oldest > 0) ago(oldest, now) else text(R.string.not_checked_yet)
}

private fun ago(moment: Long, now: Long): String {
    val minutes = ((now - moment) / 60_000).toInt()
    return when {
        minutes < 1 -> text(R.string.updated_just_now)
        minutes < 60 -> pluralText(R.plurals.updated_min_ago, minutes, minutes)
        else -> text(R.string.updated, if (DateText.days(moment, now) == 0L) DateText.time(moment) else DateText.full(moment, now))
    }
}

/** What keeps new mail from coming. */
sealed interface Trouble {
    data object Offline : Trouble
    data class LockedOut(val accountId: String) : Trouble

    /** Changes the server did not take wait for the user's decision; trying again would skip them. */
    data class Undecided(val accountId: String) : Trouble
    data class Failing(val accountId: String, val reason: String) : Trouble

    companion object {
        /** Of the [mailboxes] on show. One of several that is locked out has its mark in the list of mailboxes. [last] is what it was until now. */
        fun now(mailboxes: List<String>, lockedOut: Set<String>, statuses: Map<String, SyncStatusPayload>, last: Trouble?): Trouble? {
            mailboxes.singleOrNull()?.takeIf(lockedOut::contains)?.let { return LockedOut(it) }
            val others = mailboxes.filter { it !in lockedOut }.mapNotNull(statuses::get)
            others.firstOrNull { it.needsReview }?.let { return Undecided(it.accountId) }
            others.firstOrNull { (it.state == "error" || it.state == "retrying") && it.detail.isNotEmpty() }?.let { return Failing(it.accountId, it.detail) }
            val id = when (last) {
                is Undecided -> last.accountId
                is Failing -> last.accountId
                else -> return null
            }
            // While it is being tried again, the word stays instead of coming and going.
            return last.takeIf { others.any { it.accountId == id && (it.state == "syncing" || it.state == "writing") } }
        }
    }
}

private fun trouble(last: Trouble?): Trouble? {
    if (app.isOffline) return Trouble.Offline
    val accounts = shownAccounts
    return Trouble.now(accounts.map { it.id }, accounts.filter(app::isLockedOut).mapTo(HashSet()) { it.id }, app.syncStatuses, last)
}

/** Why no new mail is coming, and what to do about it. */
@Composable
fun ListNotices(pull: PullToFetch) {
    // What the notice says, also while it closes.
    var shown by remember { mutableStateOf(trouble(null)) }
    var isOpen by remember { mutableStateOf(shown != null) }
    val trouble = trouble(if (isOpen) shown else null)
    LaunchedEffect(trouble) {
        // A connection that is back a moment later is not worth a word.
        if (trouble is Trouble.Failing && !(isOpen && trouble == shown)) delay(1500)
        if (trouble != null) shown = trouble
        isOpen = trouble != null
    }
    Unfolding(isOpen) { shown?.let { TroubleNotice(it, pull, Modifier.padding(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 4.dp)) } }
}

@Composable
private fun TroubleNotice(trouble: Trouble, pull: PullToFetch, modifier: Modifier) {
    fun name(id: String) = app.account(id)?.let(app::name).orEmpty()
    when (trouble) {
        Trouble.Offline -> Notice(R.drawable.ic_wifi_off, str(R.string.offline_showing_mail_stored_on_this_2), modifier)
        is Trouble.LockedOut -> {
            val account = app.account(trouble.accountId) ?: return
            val isOAuth = account.authMethod == AuthMethod.Oauth
            Notice(R.drawable.ic_key, reason(account, isOAuth), modifier, true, if (isOAuth) str(R.string.sign_in_again_2) else str(R.string.update_password_2)) { app.router.present(SheetRoute.FixAccount(account.id)) }
        }
        is Trouble.Undecided -> Notice(R.drawable.ic_warning, str(R.string.actions_to_review_in, name(trouble.accountId)), modifier, true, str(R.string.review)) {
            app.router.push(Route.Account(trouble.accountId))
        }
        is Trouble.Failing -> Notice(R.drawable.ic_warning, "${name(trouble.accountId)}: ${CoreText.localized(trouble.reason)}", modifier, true, str(R.string.retry)) { pull.startFromMenu() }
    }
}

private fun reason(account: Account, isOAuth: Boolean): String {
    val last = account.lastSyncedAt?.let(DateText::full) ?: return if (isOAuth) text(R.string.the_sign_in_has_expired_so) else text(R.string.the_password_may_have_changed_so)
    return if (isOAuth) text(R.string.the_sign_in_has_expired_no, last) else text(R.string.the_password_may_have_changed_no, last)
}
