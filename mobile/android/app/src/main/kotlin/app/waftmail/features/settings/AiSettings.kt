package app.waftmail.features.settings

import androidx.compose.runtime.Composable
import app.waftmail.R
import app.waftmail.features.settings.services.AiService
import app.waftmail.features.settings.services.AiSetup
import app.waftmail.features.settings.services.ServiceCheckRows
import app.waftmail.features.settings.services.ServiceKeyRows
import app.waftmail.features.settings.services.SortingGroup
import app.waftmail.features.settings.services.SortingSetup
import app.waftmail.stores.Route
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.aiReply
import app.waftmail.stores.app
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellPage
import app.waftmail.ui.ToggleCell
import app.waftmail.ui.Unfolding
import app.waftmail.ui.plural
import app.waftmail.ui.str

private class AiPage {
    val ai = AiSetup()
    val sorting = SortingSetup()
}

/** The AI service that writes and checks mail, and the small model that sorts it. */
@Composable
fun AiSettings() {
    val page = app.router.memory(Route.Settings(SettingsPage.Ai)) { AiPage() }
    val setup = page.ai
    WhileInView({
        app.attempt { setup.appear() }
        app.attempt { page.sorting.appear() }
    }) {
        setup.leave()
        page.sorting.leave()
    }
    CellPage(str(R.string.ai_security), beside = { if (page.sorting.isLoaded) SortingGroup(page.sorting) }) {
        if (!setup.isLoaded) return@CellPage
        CellGroup(footer = str(R.string.drafts_replies_polishes_text_extracts_to)) { ToggleCell(str(R.string.enable_ai_assistant), isOn = setup.isOn, onChange = setup::turn) }
        Unfolding(setup.isOn) {
            CellGroup(str(R.string.ai_model), str(R.string.keys_are_encrypted_and_stay_on)) {
                ChoiceCell(str(R.string.provider), AiService.all.map { it.id to str(it.name) }, setup.service.id, onChoose = setup::choose)
                TitledField(str(R.string.model), setup::model, str(R.string.model_name), onEnd = setup::commit)
                ServiceKeyRows(setup, setup.service.keys)
                TitledField(str(R.string.address), setup::address, "https://", onEnd = setup::commit)
                ServiceCheckRows(str(R.string.test_connection), setup)
            }
        }
        Unfolding(setup.isOn) {
            CellGroup(str(R.string.ai_features)) {
                PageCell(str(R.string.ai_reply), SettingsPage.AiReply, plural(R.plurals.quick_replies_2, app.aiReply.quickReplies.size, app.aiReply.quickReplies.size))
                PageCell(str(R.string.to_do_extraction), SettingsPage.Todos, if (app.settings.autoExtractTodos) str(R.string.automatic) else str(R.string.manual))
                // The same switch as on the page about reading. Turning it on is the consent to send the mail, so it says what goes out.
                ToggleCell(str(R.string.review_suspicious_mail_with_ai), str(R.string.sends_domains_and_redacted_excerpts_to), setup.reviewsMail, onChange = setup::reviewMail)
            }
        }
    }
}
