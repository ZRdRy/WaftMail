package app.waftmail.features.accounts

import androidx.compose.animation.Crossfade
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.ProviderKind
import app.waftmail.features.accounts.ConnectionIssue.Remedy
import app.waftmail.ui.ButtonKind
import app.waftmail.ui.CellGroup
import app.waftmail.ui.Icon
import app.waftmail.ui.Semibold
import app.waftmail.ui.Spinner
import app.waftmail.ui.Text
import app.waftmail.ui.Unfolding
import app.waftmail.ui.WideButton
import app.waftmail.ui.colors
import app.waftmail.ui.pressable
import app.waftmail.ui.str
import app.waftmail.ui.text
import kotlinx.coroutines.delay

/** The page of one service: the address and the password, and how to get that password. */
@Composable
fun MailboxForm(model: AddMailboxModel) {
    val service = model.service
    SheetPage(str(if (model.isOther && !model.signsInOnWeb) MailService.Other.title else service.title), model::goBack) {
        if (model.signsInOnWeb) return@SheetPage WebSignInForm(model)
        val clipboard = remember { ClipboardWatch() }
        val focus = rememberEntryFocus { left ->
            if (left == EntryField.Address) model.addressEntered() else if (left == EntryField.Incoming) model.servers.suggestOutgoing()
        }
        LaunchedEffect(model) { snapshotFlow { model.address.draft.address }.collect { model.addressChanged() } }
        LaunchedEffect(Unit) {
            // Nothing has to be read or fetched before typing here.
            if (!model.isOther || model.address.input.text.isNotEmpty()) return@LaunchedEffect
            delay(380)
            focus.goTo(EntryField.Address)
        }
        fun connect() = focus.goTo(model.connect())
        if (!model.isOther) LogoTile(service.kind, Modifier.padding(top = 14.dp, bottom = 28.dp))
        Box(Modifier.padding(top = if (model.isOther) 22.dp else 0.dp)) {
            CellGroup(bottom = 8.dp) {
                AddressCell(model.address, focus) { focus.goTo(EntryField.Secret) }
                SecretCell(
                    str(service.secret.label), model.secret, str(service.secret.title), EntryField.Secret, focus, clipboard,
                    action = if (model.showsServers) ImeAction.Next else ImeAction.Go,
                ) { if (model.showsServers) focus.goTo(EntryField.Incoming) else connect() }
            }
        }
        val issue = model.shownIssue
        val hasLink = model.isOther && !model.showsServers && issue?.remedy != Remedy.EditServers
        val gap = if (hasLink) 10.dp else 22.dp
        Unfolding(issue == null && model.isOther && (model.search != ServerSearch.Idle || !model.showsServers), closed = 14.dp) { SearchNote(model, Modifier.padding(bottom = gap)) }
        Appearing(issue) { IssueCard(it, Modifier.padding(bottom = gap), model::resolve) }
        if (model.offersZohoPlans) ZohoPlans(model)
        Unfolding(model.showsServers) { ServerFields(model.servers, model.address.draft.address, focus, ::connect) }
        if (service.steps.isNotEmpty()) PasswordGuide(service) {
            focus.goTo(null)
            WebTab.open(it)
        }
        if (hasLink) {
            LinkButton(if (model.servers.draft.incoming.host.isEmpty()) str(R.string.enter_servers_manually) else str(R.string.edit_servers), Modifier.padding(bottom = 6.dp)) { model.showsServers = true }
        }
        WideButton(str(R.string.connect), Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 10.dp), isEnabled = !model.isBlocked, onClick = ::connect)
    }
}

/** Where the search for the servers is, or that there will be one. */
@Composable
private fun SearchNote(model: AddMailboxModel, modifier: Modifier) {
    Box(modifier.fillMaxWidth().padding(horizontal = 32.dp)) {
        val search = model.search
        val news = search.confirmation(model.servers.draft.isReceiveOnly)
        when {
            search is ServerSearch.Running -> Searching(search.domain)
            news != null -> Row(Modifier.semantics(true) {}, Arrangement.spacedBy(7.dp)) {
                Icon(R.drawable.ic_check_circle_fill, size = 17.dp, tint = colors.positive)
                Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                    Text(str(news.first), size = 13.sp, color = colors.ink2)
                    Text(str(news.second), size = 13.sp, color = colors.ink3)
                }
            }
            else -> Text(str(R.string.once_you_enter_the_address_waft), size = 13.sp, color = colors.ink3)
        }
    }
}

@Composable
private fun Searching(domain: String) {
    var isSlow by remember(domain) { mutableStateOf(false) }
    LaunchedEffect(domain) {
        delay(6_000)
        isSlow = true
    }
    Row(Modifier.semantics(true) {}, Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        Spinner(15.dp, colors.ink3)
        Crossfade(isSlow) { Text(if (it) str(R.string.still_looking_for_the_servers_of, domain) else str(R.string.finding_the_mail_servers_for, domain), size = 13.sp, color = colors.ink3) }
    }
}

@Composable
private fun ZohoPlans(model: AddMailboxModel) = CellGroup(footer = str(R.string.not_sure_start_with_the_first)) {
    val now = ZohoPlan.of(model.servers.draft)
    MenuCell(str(R.string.mailbox_type), str(now.title)) {
        for (plan in ZohoPlan.entries) item(text(plan.title), isChecked = plan == now) { model.useZoho(plan) }
    }
}

/** How to get the password that lets a mail app in, step by step, and the page where that happens. */
@Composable
fun PasswordGuide(service: MailService, open: (String) -> Unit) {
    CellGroup(str(service.secret.heading), service.note?.let { str(it) }, bottom = if (service.page == null) 22.dp else 12.dp) {
        Column(Modifier.padding(horizontal = 16.dp, vertical = 6.dp)) {
            service.steps.forEachIndexed { at, step ->
                Row(
                    Modifier.semantics(true) {}.then(if (step.page == null) Modifier else Modifier.pressable(scale = 0.98f) { open(step.page) }).fillMaxWidth().padding(vertical = 10.dp),
                    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
                ) {
                    Box(Modifier.size(25.dp).background(colors.brandSoft, CircleShape), Alignment.Center) {
                        Text((at + 1).toString(), size = 14.sp, weight = Semibold, color = colors.brandText)
                    }
                    Text(str(step.text), Modifier.weight(1f), 15.5.sp, lineSpacing = 2f)
                    if (step.page != null) Icon(R.drawable.ic_arrow_outward, size = 18.dp, tint = colors.ink3)
                }
            }
        }
    }
    if (service.page != null) {
        WideButton(
            service.pageTitle(), Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, bottom = 22.dp), ButtonKind.Soft, R.drawable.ic_arrow_outward,
        ) { open(service.page) }
    }
}

/** The button that leads to its page. Chinese sets a space between a Latin name and what follows. */
@Composable
fun MailService.pageTitle(): String {
    if (kind == ProviderKind.Zoho) return str(R.string.read_zohos_guide)
    val name = str(title)
    return if (name.last().code < 128) str(R.string.open_settings_2, name) else str(R.string.open_settings_3, name)
}

/** Signing in on the service's own web page. The password never passes through the app. */
@Composable
private fun WebSignInForm(model: AddMailboxModel) {
    val account = str(model.service.webAccount)
    val canSignIn = model.canSignInOnWeb(model.service.kind)
    LogoTile(model.service.kind, Modifier.padding(top = 14.dp, bottom = 16.dp))
    Column(Modifier.padding(start = 30.dp, end = 30.dp, bottom = 28.dp), Arrangement.spacedBy(6.dp), Alignment.CenterHorizontally) {
        Text(str(R.string.sign_in_with, account), Modifier.semantics { heading() }, 22.sp, Semibold, align = TextAlign.Center)
        Text(
            if (canSignIn) str(R.string.this_opens_the_sign_in_page_2, account) else str(R.string.sign_in_isnt_enabled_in_this_2, account),
            size = 15.5.sp, color = colors.ink2, align = TextAlign.Center, lineSpacing = 3f, isBalanced = true,
        )
    }
    Appearing(model.shownIssue) { IssueCard(it, Modifier.padding(bottom = 22.dp), model::resolve) }
    val width = Modifier.fillMaxWidth().padding(horizontal = 30.dp)
    if (canSignIn) WideButton(str(R.string.text_continue), width) { model.signInOnWeb() } else WideButton(str(R.string.add_another_mailbox), width, ButtonKind.Soft, onClick = model::goBack)
    if (model.service.steps.isNotEmpty()) LinkButton(str(R.string.use_an_app_password_instead), Modifier.padding(top = 4.dp), onClick = model::signInWithPassword)
}
