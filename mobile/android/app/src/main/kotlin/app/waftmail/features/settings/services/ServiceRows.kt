package app.waftmail.features.settings.services

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.net.toUri
import app.waftmail.R
import app.waftmail.features.settings.ActionCell
import app.waftmail.features.settings.FieldKind
import app.waftmail.features.settings.TitledField
import app.waftmail.features.settings.UnfoldingFor
import app.waftmail.mail.MailLinks
import app.waftmail.ui.BarIcon
import app.waftmail.ui.Cell
import app.waftmail.ui.Haptic
import app.waftmail.ui.Icon
import app.waftmail.ui.Selectable
import app.waftmail.ui.Spinner
import app.waftmail.ui.Text
import app.waftmail.ui.Unfolding
import app.waftmail.ui.colors
import app.waftmail.ui.plural
import app.waftmail.ui.str

/**
 * The key of a service: a field for a new one, a button that removes the one kept, and the page where the
 * service hands them out.
 */
@Composable
fun ServiceKeyRows(setup: ServiceSetup, source: KeySource? = null) {
    val isKept = setup.hasKey && setup.needsKey
    val clear: (@Composable () -> Unit)? = if (!isKept || setup.key.isNotEmpty()) null else {
        { BarIcon(R.drawable.ic_cancel_fill, str(R.string.clear_key), iconSize = 19.dp, tint = colors.ink4, onClick = setup::askToRemoveKey) }
    }
    TitledField(str(R.string.key), setup::key, if (setup.isSwitching) "" else str(R.string.tested_when_pasted), FieldKind.Secret, isKept, trailing = clear, onEnd = setup::commit)
    LaunchedEffect(setup) {
        var before = setup.key.length
        snapshotFlow { setup.key.length }.collect { now ->
            // Pasted, not typed: nothing more is coming.
            if (now >= before + 8) setup.commit()
            before = now
        }
    }
    UnfoldingFor(source?.takeIf { !setup.hasKey && !setup.isSwitching }) { shown ->
        val name = str(shown.name)
        // A Chinese name sits in the sentence without spaces around it.
        val title = if (name.any { it in '\u4e00'..'\u9fff' }) str(R.string.get_a_key_from, name) else str(R.string.get_a_key_from_2, name)
        ActionCell(title, onClick = { MailLinks.show(shown.page.toUri()) }) { Icon(R.drawable.ic_arrow_outward, size = 20.dp, tint = colors.brandText) }
    }
}

/** The row that tries a service, what came of it, and what to do if it failed. */
@Composable
fun ServiceCheckRows(title: String, setup: ServiceSetup) {
    val check = setup.check
    val gap = setup.gap
    LaunchedEffect(setup) {
        var known = setup.check
        snapshotFlow { setup.check }.collect { now ->
            if (now != known) when (now) {
                is ServiceCheck.Works -> Haptic.success()
                is ServiceCheck.Fails -> Haptic.warning()
                else -> {}
            }
            known = now
        }
    }
    ActionCell(title, gap == null && check != ServiceCheck.Trying, setup::tryService) {
        when (check) {
            ServiceCheck.Trying -> Spinner()
            is ServiceCheck.Works -> {
                val words = plural(R.plurals.connected_milliseconds, check.milliseconds, check.milliseconds)
                Row(
                    Modifier.clearAndSetSemantics {
                        contentDescription = words
                        liveRegion = LiveRegionMode.Polite
                    },
                    Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
                ) {
                    Icon(R.drawable.ic_check, size = 19.dp, tint = colors.positive)
                    Text(plural(R.plurals.ms, check.milliseconds, check.milliseconds), size = 16.sp, color = colors.ink3, hasEvenDigits = true)
                }
            }
            is ServiceCheck.Fails, null -> if (gap != null) Text(str(gap), size = 16.sp, color = colors.ink3)
        }
    }
    UnfoldingFor((check as? ServiceCheck.Works)?.sample?.ifEmpty { null }) { Cell(str(R.string.translation_preview), it) }
    UnfoldingFor(check as? ServiceCheck.Fails) { FailureRow(it) }
    Unfolding(check is ServiceCheck.Fails && setup.typedKey.isNotEmpty()) { ActionCell(str(R.string.save_the_key_anyway), onClick = setup::keepAnyway) }
}

@Composable
private fun FailureRow(failure: ServiceCheck.Fails) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp).semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
        Arrangement.spacedBy(9.dp),
    ) {
        Icon(R.drawable.ic_error, Modifier.padding(top = 1.dp), 18.dp, colors.danger)
        Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
            Text(failure.message, size = 15.sp)
            if (failure.detail.isNotEmpty() && failure.detail != failure.message) Selectable { Text(failure.detail, size = 13.sp, color = colors.ink3, lines = 6) }
        }
    }
}
