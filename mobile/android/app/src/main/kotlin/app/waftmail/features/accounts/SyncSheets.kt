package app.waftmail.features.accounts

import androidx.annotation.StringRes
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.WebDavAction
import app.waftmail.core.WebDavCertificate
import app.waftmail.core.WebDavChoice
import app.waftmail.core.WebDavPreviewItem
import app.waftmail.core.WebDavVersion
import app.waftmail.features.accounts.BackupModel.Work
import app.waftmail.ui.BlankState
import app.waftmail.ui.Cell
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellValue
import app.waftmail.ui.DateText
import app.waftmail.ui.FittedSheet
import app.waftmail.ui.Haptic
import app.waftmail.ui.HoldSheet
import app.waftmail.ui.Icon
import app.waftmail.ui.Mark
import app.waftmail.ui.Selectable
import app.waftmail.ui.SheetFooter
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.Text
import app.waftmail.ui.WideButton
import app.waftmail.ui.colors
import app.waftmail.ui.cssColor
import app.waftmail.ui.plural
import app.waftmail.ui.str
import app.waftmail.ui.tappable

/**
 * A device at home shows a certificate it made for itself. Only its owner can say whether it is the right one.
 */
@Composable
fun CertificateSheet(certificate: WebDavCertificate, trust: () -> Unit) {
    FittedSheet({ SheetHeader(str(R.string.confirm_this_devices_certificate)) }, { SheetFooter { WideButton(str(R.string.trust_and_connect), onClick = trust) } }) {
        SheetIntro(str(R.string.uses_a_certificate_it_made_itself, certificate.host))
        CellGroup(footer = str(R.string.compare_it_with_the_sha_256), bottom = 12.dp) {
            if (certificate.name != null) Cell(str(R.string.name)) { CellValue(certificate.name, Mark.None) }
            if (certificate.expires != null) Cell(str(R.string.valid_until)) { CellValue(DateText.day(certificate.expires), Mark.None) }
            Column(Modifier.semantics(true) {}.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp), Arrangement.spacedBy(5.dp)) {
                Text(str(R.string.fingerprint))
                // In pairs, as certificates are shown everywhere.
                Selectable {
                    Text(certificate.fingerprint.uppercase().chunked(2).joinToString(" "), size = 13.sp, color = colors.ink2, lineSpacing = 3f, isMono = true)
                }
            }
        }
    }
}

/** What a sheet is about, above what is on it. */
@Composable
fun SheetIntro(text: String) = Text(text, Modifier.fillMaxWidth().padding(start = 24.dp, end = 24.dp, bottom = 16.dp), 15.sp, color = colors.ink2, lineSpacing = 3f)

/**
 * What syncing is about to change, and which version to keep where two devices disagree. [found]: as it
 * was when the sheet opened; the choices are in the model.
 */
@Composable
fun SyncPlanSheet(model: BackupModel, found: BackupModel.Plan) {
    val plan = model.plan ?: found
    val isBusy = model.work == Work.Applying
    HoldSheet(isBusy)
    FittedSheet({ SheetHeader(str(R.string.sync_preview)) }, {
        SheetFooter {
            val title = when {
                isBusy -> str(R.string.syncing)
                plan.undecided > 0 -> plural(R.plurals.mailboxes_left_to_choose, plan.undecided, plan.undecided)
                plan.isFirst -> str(R.string.start_syncing)
                else -> str(R.string.apply_sync)
            }
            WideButton(title, isEnabled = isBusy || plan.undecided == 0 && model.work == null, isBusy = isBusy) { model.apply(plan) }
        }
    }) {
        if (plan.preview.items.isEmpty()) BlankState(str(R.string.both_sides_match), str(R.string.changes_to_names_groups_and_servers), isSmall = true)
        if (plan.conflicts.isNotEmpty()) {
            Text(str(R.string.these_mailboxes_were_changed_on_both), Modifier.padding(start = 32.dp, end = 32.dp, bottom = 14.dp), 15.sp, color = colors.ink2)
        }
        for (item in plan.conflicts) {
            CellGroup(item.email) {
                for (side in WebDavChoice.entries) {
                    VersionCell(item, side, plan.choices[item.id] == side) {
                        Haptic.tick()
                        model.plan = plan.copy(choices = plan.choices + (item.id to side))
                    }
                }
            }
        }
        PlanGroup(str(R.string.add_to_this_device), plan.items(WebDavAction.Import), str(R.string.each_needs_one_sign_in_before))
        PlanGroup(str(R.string.save_to_cloud_drive), plan.items(WebDavAction.Upload))
        PlanGroup(str(R.string.update_profile), plan.items(WebDavAction.Update))
        PlanGroup(str(R.string.no_longer_synced), plan.items(WebDavAction.StopSharing), str(R.string.the_mailboxes_and_their_mail_stay))
    }
}

@Composable
private fun PlanGroup(header: String, items: List<WebDavPreviewItem>, footer: String? = null) {
    if (items.isEmpty()) return
    CellGroup(header, footer) { for (item in items) Cell(item.email, if (item.keepLocalServer) str(R.string.keeps_the_mail_servers_set_on) else null) }
}

/** One of the two versions of a mailbox that two devices disagree about. */
@Composable
private fun VersionCell(item: WebDavPreviewItem, side: WebDavChoice, isChosen: Boolean, onChoose: () -> Unit) {
    val isHere = side == WebDavChoice.Local
    val version = if (isHere) item.local else item.cloud
    Row(
        Modifier.tappable(role = Role.RadioButton, onClick = onChoose).semantics(true) { selected = isChosen }.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
            Text(if (isHere) str(R.string.keep_this_devices_version) else str(R.string.keep_the_cloud_version))
            if (version == null) {
                Text(
                    if (isHere) str(R.string.removed_on_this_device_choose_this) else str(R.string.the_other_device_no_longer_syncs), size = 14.sp, color = colors.ink3,
                )
            } else for (line in version.differences(if (isHere) item.cloud else item.local)) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = if (line.isColor) Alignment.CenterVertically else Alignment.Top) {
                    Text(str(line.label), size = 14.sp, color = colors.ink3)
                    if (line.isColor) Box(Modifier.size(11.dp).background(cssColor(line.value.orEmpty()) ?: colors.ink4, CircleShape)) else Text(line.value ?: str(R.string.none_2), size = 14.sp, color = colors.ink2)
                }
            }
        }
        ChoiceTick(isChosen)
    }
}

/** Whether something in a list is picked. */
@Composable
fun ChoiceTick(isChosen: Boolean) =
    Icon(if (isChosen) R.drawable.ic_check_circle_fill else R.drawable.ic_radio_button_unchecked, size = 25.dp, tint = if (isChosen) colors.brand else colors.ink4)

/** One thing two versions of a mailbox have another way. `null`: this one has none. */
data class Difference(@StringRes val label: Int, val value: String?, val isColor: Boolean = false)

/** What this version has another way than [other], or what describes it best without another. */
fun WebDavVersion.differences(other: WebDavVersion?): List<Difference> {
    fun words(@StringRes label: Int, read: (WebDavVersion) -> String): Difference? {
        val own = read(this)
        return Difference(label, own.ifEmpty { null }).takeIf { if (other == null) own.isNotEmpty() else own != read(other) }
    }
    fun server(@StringRes label: Int, read: (WebDavVersion) -> String?) = Difference(label, read(this)).takeIf { it.value != other?.let(read) }
    return listOfNotNull(
        words(R.string.name) { it.alias }, words(R.string.from) { it.displayName }, words(R.string.group) { it.group },
        server(R.string.incoming) { it.incoming }, server(R.string.outgoing) { it.outgoing }, words(R.string.signature) { it.signature },
        Difference(R.string.color, color, isColor = true).takeIf { other != null && !color.equals(other.color, ignoreCase = true) },
    )
}
