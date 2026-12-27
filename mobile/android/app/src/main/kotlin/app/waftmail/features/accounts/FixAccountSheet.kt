package app.waftmail.features.accounts

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withLink
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.Account
import app.waftmail.core.AuthMethod
import app.waftmail.core.ProviderKind
import app.waftmail.stores.AppModel
import app.waftmail.stores.app
import app.waftmail.ui.ButtonKind
import app.waftmail.ui.CellGroup
import app.waftmail.ui.FittedSheet
import app.waftmail.ui.GroupFooter
import app.waftmail.ui.HoldSheet
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.SheetFooter
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.Text
import app.waftmail.ui.WideButton
import app.waftmail.ui.colors
import app.waftmail.ui.str
import app.waftmail.ui.text

/**
 * Lets a mailbox in again: its server no longer takes the saved password, or the sign-in on the web has run
 * out. The mail that came meanwhile is fetched right after.
 */
@Composable
fun FixAccountSheet(id: String) {
    val sheet = LocalSheet.current
    val account = app.account(id)
    // Removed meanwhile. While the mailbox still opens, nothing is known of its accounts.
    val isGone = account == null && app.phase == AppModel.Phase.Ready
    LaunchedEffect(isGone) { if (isGone) sheet?.close() }
    val known = rememberLast(account) ?: return
    if (known.authMethod == AuthMethod.Oauth) WebSignInAgain(known) else NewPassword(known)
}

/** Which mailbox the sheet is about. */
@Composable
private fun MailboxMark(account: Account) {
    Column(Modifier.fillMaxWidth().padding(start = 30.dp, end = 30.dp, top = 14.dp, bottom = 16.dp), Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally) {
        LogoTile(account.provider, email = account.email)
        Text(account.email, size = 15.5.sp, color = colors.ink2, lines = 1, overflow = TextOverflow.MiddleEllipsis)
    }
}

@Composable
private fun NewPassword(account: Account) {
    val sheet = LocalSheet.current
    val service = MailService.of(account.provider)
    // Only a mailbox whose servers were filled in may sign in with something else than its address.
    val asksForName = account.provider == ProviderKind.CustomImap
    val secret = remember { TextFieldState() }
    val loginName = remember { TextFieldState(account.serverConfig.loginName.orEmpty()) }
    val clipboard = remember { ClipboardWatch() }
    val job = remember { SheetJob() }
    val focus = rememberEntryFocus()
    fun save() {
        val typed = service.secret.cleaned(secret.words)
        if (typed.isEmpty()) return focus.goTo(EntryField.Secret)
        focus.goTo(null)
        val host = account.serverConfig.run { pop3?.host ?: imapHost }
        job.run({ ConnectionIssue.read(it, service.secret, app.isOffline, HomeNetwork.hasHost(host)) }) {
            if (!HomeNetwork.mayReach(host)) throw Obstacle(ConnectionIssue.NotAllowed)
            app.core.updatePassword(account.id, typed, loginName.words.trim().takeIf { asksForName })
            secret.words = ""
            welcomeBack(account)
            sheet?.close()
        }
    }
    HoldSheet(job.isRunning)
    SharedLabels {
        FittedSheet({ SheetHeader(str(R.string.update_password_2)) }, {
            SheetFooter { WideButton(if (job.isRunning) str(R.string.verifying) else str(R.string.verify_and_save), isBusy = job.isRunning, onClick = ::save) }
        }) {
            MailboxMark(account)
            CellGroup(bottom = 8.dp) {
                if (asksForName) EntryTextCell(str(R.string.username), loginName, account.email, EntryField.LoginName, focus, EntryKind.User) { focus.goTo(EntryField.Secret) }
                SecretCell(str(service.secret.label), secret, str(service.secret.renewal), EntryField.Secret, focus, clipboard, action = ImeAction.Go, onAction = ::save)
            }
            GroupFooter(origin(service) { focus.goTo(null) })
            SheetIssue(job)
        }
    }
}

/** Where a new one comes from, with the way there. */
@Composable
private fun origin(service: MailService, onLeave: () -> Unit) = buildAnnotatedString {
    append(str(service.secret.origin))
    val page = service.page.takeIf { service.secret != Secret.Password } ?: return@buildAnnotatedString
    append(sentenceGap())
    withLink(LinkAnnotation.Clickable("page", TextLinkStyles(SpanStyle(colors.brandText))) {
        onLeave()
        WebTab.open(page)
    }) { append(str(R.string.create_one)) }
}

@Composable
private fun WebSignInAgain(account: Account) {
    val sheet = LocalSheet.current
    val name = str(MailService.of(account.provider).webAccount)
    val job = remember { SheetJob() }
    val canSignIn by produceState(true) {
        value = runCatching { app.core.providerPresets() }.getOrNull()?.firstOrNull { it.id == account.provider }?.oauthConfigured != false
    }
    HoldSheet(job.isRunning)
    DisposableEffect(job) { onDispose { if (job.isRunning) WebSignIn.close() } }
    FittedSheet({ SheetHeader(str(R.string.sign_in_again_2)) }, {
        SheetFooter {
            if (!canSignIn) return@SheetFooter WideButton(str(R.string.got_it), kind = ButtonKind.Soft) { sheet?.close() }
            WideButton(if (job.isRunning) str(R.string.signing_in) else str(R.string.sign_in_with, name), isBusy = job.isRunning) {
                job.run({ ConnectionIssue.readWebSignIn(it, app.isOffline) }) {
                    if (WebSignIn.run(account.provider, accountId = account.id) == null) return@run
                    welcomeBack(account)
                    sheet?.close()
                }
            }
        }
    }) {
        MailboxMark(account)
        Text(
            if (canSignIn) str(R.string.this_opens_the_sign_in_page, name) else str(R.string.sign_in_isnt_enabled_in_this, name),
            Modifier.fillMaxWidth().padding(start = 30.dp, end = 30.dp, bottom = 16.dp), 15.sp, color = colors.ink3, align = TextAlign.Center, lineSpacing = 3f, isBalanced = true,
        )
        SheetIssue(job)
    }
}

/** The mailbox receives again; the mail code has begun to fetch what it missed. */
private suspend fun welcomeBack(account: Account) {
    app.reload()
    val name = app.name(account)
    app.toasts.show(if (name.isNotEmpty() && name.last().code < 128) text(R.string.is_receiving_mail_again, name) else text(R.string.is_receiving_mail_again_2, name), R.drawable.ic_drafts)
}
