package app.waftmail.features.accounts

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.features.accounts.AddMailboxModel.Page
import app.waftmail.stores.AddMailboxStart
import app.waftmail.stores.Route
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.app
import app.waftmail.ui.CardShape
import app.waftmail.ui.Cell
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellIcon
import app.waftmail.ui.CellValue
import app.waftmail.ui.HoldSheet
import app.waftmail.ui.ProviderIcon
import app.waftmail.ui.Text
import app.waftmail.ui.cardColor
import app.waftmail.ui.colors
import app.waftmail.ui.pressable
import app.waftmail.ui.str

/** Adding a mailbox: pick the service, sign in, and mail starts coming in. */
@Composable
fun AddMailboxSheet(start: AddMailboxStart) {
    val model = remember { AddMailboxModel(start) }
    HoldSheet(model.holdsSheet)
    LaunchedEffect(model) {
        model.load()
        AccountScenes.arrange(model)
    }
    SheetPages(model.page, model.back, model::goBack, isFurther = { to, from -> to > from }) { page ->
        when (page) {
            Page.Services -> ServiceGrid(model)
            Page.Form -> MailboxForm(model)
            Page.Connecting -> ConnectingPage(model)
            Page.Connected -> ConnectedPage(model)
            Page.Backup -> SheetPage(str(R.string.restore_from_backup), model::goBack) { BackupContent(model.backup, isRestoring = true) }
        }
    }
}

/** The services to choose from. */
@Composable
private fun ServiceGrid(model: AddMailboxModel) {
    SheetPage(str(R.string.add_account_2)) {
        Text(
            str(R.string.choose_a_mail_service_passwords_and), Modifier.fillMaxWidth().padding(start = 24.dp, end = 24.dp, bottom = 14.dp), 15.sp,
            color = colors.ink2, align = TextAlign.Center, lineSpacing = 3f, isBalanced = true,
        )
        Column(Modifier.padding(start = 16.dp, end = 16.dp, bottom = 20.dp), Arrangement.spacedBy(10.dp)) {
            for (row in model.services.chunked(3)) Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                for (service in row) ServiceCard(service, Modifier.weight(1f)) { model.pick(service) }
                repeat(3 - row.size) { Box(Modifier.weight(1f)) }
            }
        }
        CellGroup {
            Cell(str(R.string.other_mailbox), str(R.string.finds_the_servers_for_you_imap), icon = { CellIcon(R.drawable.ic_alternate_email) }, onClick = { model.pick(MailService.Other) }) { CellValue() }
            Cell(str(R.string.restore_from_backup), str(R.string.sign_in_to_all_mailboxes_at), icon = { CellIcon(R.drawable.ic_cloud_download) }, onClick = {
                // The settings have a page for this. While there is no mailbox there are no settings to go to, so it opens here.
                if (app.accounts.isEmpty()) model.openBackup() else app.router.push(Route.Settings(SettingsPage.Backup))
            }) { CellValue() }
        }
    }
}

@Composable
private fun ServiceCard(service: MailService, modifier: Modifier, onClick: () -> Unit) {
    Column(
        modifier.pressable(corner = 24.dp, onClick = onClick).semantics(true) {}.background(cardColor, CardShape).heightIn(min = 96.dp).padding(horizontal = 6.dp, vertical = 12.dp),
        Arrangement.spacedBy(9.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
    ) {
        ProviderIcon(service.kind, size = 40.dp, radius = 13.dp)
        Text(str(service.title), size = 14.sp, lines = 1, autoSize = TextAutoSize.StepBased(11.sp, 14.sp))
    }
}
