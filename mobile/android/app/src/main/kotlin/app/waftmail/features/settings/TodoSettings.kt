package app.waftmail.features.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.stores.app
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellPage
import app.waftmail.ui.Haptic
import app.waftmail.ui.Icon
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.TextButton
import app.waftmail.ui.ToggleCell
import app.waftmail.ui.Unfolding
import app.waftmail.ui.colors
import app.waftmail.ui.pressable
import app.waftmail.ui.str
import app.waftmail.ui.text

/** Whether the AI looks for to-dos in new mail, how far back, and what counts as one. */
@Composable
fun TodoSettings() {
    val settings = app.settings
    CellPage(str(R.string.to_do_extraction), beside = { RuleGroup() }) {
        CellGroup(footer = str(R.string.when_on_unread_mail_in_this)) {
            ToggleCell(str(R.string.extract_to_dos_automatically), isOn = settings.autoExtractTodos) { on -> app.updateSettings { it.copy(autoExtractTodos = on) } }
            Unfolding(settings.autoExtractTodos) {
                SegmentCell(listOf(24 to str(R.string.text_24_hours), 48 to str(R.string.text_48_hours), 168 to str(R.string.text_7_days)), settings.todoScanHours) { hours -> app.updateSettings { it.copy(todoScanHours = hours) } }
            }
            Unfolding(settings.autoExtractTodos && !app.aiEnabled) { AiHintCell() }
        }
    }
}

@Composable
private fun RuleGroup() {
    val rules = app.settings.todoRules
    // No higher than the heading it stands beside.
    val restore: @Composable () -> Unit = {
        TextButton(str(R.string.restore_defaults), Modifier.offset(x = 6.dp).height(18.dp).wrapContentHeight(unbounded = true), 13f, Semibold, onClick = ::restore)
    }
    CellGroup(str(R.string.extraction_rules), accessory = restore.takeIf { rules.isNotEmpty() }) {
        LongTextCell(str(R.string.extraction_rules), rules, str(R.string.for_example_only_things_i_have), limit = 1000, onSave = ::keep)
        val lines = rules.lines().map(String::trim).filter(String::isNotEmpty)
        FlowRow(Modifier.padding(horizontal = 16.dp, vertical = 14.dp), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
            for (example in listOf(str(R.string.only_things_i_have_to_do), str(R.string.ignore_marketing_newsletters_and_system_noti), str(R.string.meeting_invitations_count_as_to_dos), str(R.string.keep_to_do_titles_under_8))) {
                val isOn = example in lines
                // Each is a line of its own, so that it can be taken out again.
                ExampleChip(example, isOn) { keep((if (isOn) lines - example else lines + example).joinToString("\n")) }
            }
        }
    }
}

/** A rule most people want: a tap writes it down, another takes it out. */
@Composable
private fun ExampleChip(rule: String, isOn: Boolean, onClick: () -> Unit) = Row(
    Modifier.pressable(role = Role.Checkbox) {
        Haptic.tick()
        onClick()
    }.semantics { toggleableState = ToggleableState(isOn) }.background(colors.wash, CircleShape).padding(horizontal = 12.dp, vertical = 8.dp),
    Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
) {
    Icon(if (isOn) R.drawable.ic_check else R.drawable.ic_add, size = 16.dp, tint = if (isOn) colors.brand else colors.ink3)
    Text(rule, size = 14.sp)
}

private fun keep(rules: String) = app.updateSettings { it.copy(todoRules = rules) }

private fun restore() {
    val before = app.settings.todoRules
    keep("")
    app.toasts.show(text(R.string.extraction_rules_restored_to_defaults), R.drawable.ic_history) { keep(before) }
}
