package app.waftmail.features.settings.services

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.features.settings.ActionCell
import app.waftmail.features.settings.ChoiceCell
import app.waftmail.features.settings.TitledField
import app.waftmail.features.settings.UnfoldingFor
import app.waftmail.features.settings.services.SortingSetup.Feature
import app.waftmail.ui.CellGroup
import app.waftmail.ui.DateText
import app.waftmail.ui.LinedColumn
import app.waftmail.ui.Semibold
import app.waftmail.ui.Spinner
import app.waftmail.ui.Text
import app.waftmail.ui.ToggleCell
import app.waftmail.ui.Unfolding
import app.waftmail.ui.colors
import app.waftmail.ui.plural
import app.waftmail.ui.str

/** The model that sorts the inbox: the part of the AI page about it. */
@Composable
fun SortingGroup(setup: SortingSetup) {
    val status = SortingStatus
    val isReady = setup.isOn && setup.missing == null && setup.hasKey
    LaunchedEffect(Unit) { status.load() }
    val purpose = str(R.string.a_small_fast_inexpensive_model_sorts)
    val privacy = str(R.string.for_received_mail_only_the_senders)
    CellGroup(str(R.string.automatic_sorting), if (setup.isOn) "$purpose\n$privacy" else purpose) {
        ToggleCell(str(R.string.use_a_decision_model), if (isReady && status.error == null) statusLine(status) else null, setup.isOn, onChange = setup::turn)
        Unfolding(setup.isOn) {
            LinedColumn {
                UnfoldingFor(status.error.takeIf { isReady }) { error ->
                    LinedColumn {
                        Problem(error)
                        ActionCell(str(R.string.sort_again), !status.isRetrying, status::retry) { if (status.isRetrying) Spinner() }
                    }
                }
                ChoiceCell(str(R.string.service), SortingService.all.map { it.id to str(it.name) }, setup.service.id, onChoose = setup::choose)
                Unfolding(setup.service.takesAddress) {
                    val isAliyun = setup.service.id == SortingService.ALIYUN
                    TitledField(
                        if (isAliyun) "API Host" else str(R.string.address), setup::address, if (isAliyun) str(R.string.or_workspace_id_llm) else "https://",
                        onEnd = setup::commit,
                    )
                }
                TitledField(str(R.string.model), setup::model, str(R.string.model_name), onEnd = setup::commit)
                Unfolding(setup.service.id == SortingService.CUSTOM) {
                    val ways = listOf(SortingService.CHAT to str(R.string.chat_model), SortingService.DECISIONS to str(R.string.decision_model_interface))
                    ChoiceCell(str(R.string.text_interface), ways, setup.fields.speech, onChoose = setup::speak)
                }
                ServiceKeyRows(setup, setup.service.keys)
                ServiceCheckRows(str(R.string.test_connection), setup)
                FeatureCell(setup, Feature.Reply, str(R.string.find_mail_that_needs_a_reply))
                FeatureCell(setup, Feature.Categories, str(R.string.sort_into_categories))
                FeatureCell(setup, Feature.SendCheck, str(R.string.check_for_missing_attachments), str(R.string.sends_the_drafts_subject_and_text))
                FeatureCell(setup, Feature.Phishing, str(R.string.flag_suspicious_mail), str(R.string.local_rules_still_set_the_risk))
                val sorts = setup.features.any { it != Feature.SendCheck }
                ActionCell(if (status.isBackfilling) str(R.string.stop_sorting) else str(R.string.sort_the_last_300_messages), isReady && sorts, status::toggleBackfill) {
                    if (status.isBackfilling) Spinner()
                }
            }
        }
    }
}

@Composable
private fun FeatureCell(setup: SortingSetup, feature: Feature, title: String, detail: String? = null) =
    ToggleCell(title, detail, feature in setup.features) { setup.want(feature, it) }

@Composable
private fun statusLine(status: SortingStatus): String {
    val at = status.sortedAt
    return if (status.isWorking) str(R.string.sorting_new_mail) else if (at == null) str(R.string.ready_new_mail_is_sorted_automatically) else plural(R.plurals.sorted_new_messages_at, status.sorted, DateText.time(at), status.sorted)
}

@Composable
private fun Problem(error: String) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp).semantics(mergeDescendants = true) {}, Arrangement.spacedBy(4.dp)) {
        Text(str(R.string.sorting_paused), size = 15.sp, weight = Semibold, color = colors.danger)
        Text(error, size = 15.sp)
    }
}
