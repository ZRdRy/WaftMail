package app.waftmail.features.settings

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import app.waftmail.R
import app.waftmail.features.settings.services.ServiceCheckRows
import app.waftmail.features.settings.services.ServiceKeyRows
import app.waftmail.features.settings.services.TranslationEngine
import app.waftmail.features.settings.services.TranslationSetup
import app.waftmail.stores.Route
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.app
import app.waftmail.ui.Cell
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellPage
import app.waftmail.ui.CellValue
import app.waftmail.ui.Haptic
import app.waftmail.ui.Mark
import app.waftmail.ui.Spinner
import app.waftmail.ui.Unfolding
import app.waftmail.ui.pluralText
import app.waftmail.ui.str
import app.waftmail.ui.text
import java.util.Locale

/** What mail is translated into, when, and by whom. */
@Composable
fun TranslationSettings() {
    val setup = app.router.memory(Route.Settings(SettingsPage.Translation)) { TranslationSetup() }
    WhileInView({ app.attempt { setup.appear() } }, setup::leave)
    CellPage(str(R.string.word_translation), beside = { if (setup.isLoaded) EngineGroups(setup) }) {
        if (!setup.isLoaded) return@CellPage
        CellGroup {
            val shown = LanguageNames.of(setup.target.ifEmpty { str(R.string.language) })
            ChoiceCell(str(R.string.translate_into), listOf("" to str(R.string.same_as_interface_language)) + LanguageNames.targets, setup.target, shown, setup::translateInto)
            SegmentCell(listOf(false to str(R.string.manually), true to str(R.string.automatically)), setup.isAutomatic, setup::translateAlways)
        }
        CellGroup(str(R.string.translation_engine), str(R.string.keeps_the_messages_layout_links_and)) {
            for (engine in TranslationEngine.entries) {
                val isChosen = engine == setup.engine
                Cell(str(engine.title), str(engine.detail), Modifier.semantics { selected = isChosen }, onClick = {
                    if (!isChosen) Haptic.tick()
                    setup.choose(engine)
                }) { CellValue(mark = if (isChosen) Mark.Tick else Mark.None) }
            }
        }
    }
}

/** What belongs to the engine that is chosen, and whether it works. */
@Composable
private fun EngineGroups(setup: TranslationSetup) {
    UnfoldingFor(setup.engine.takeIf { it.takesKey }) { engine ->
        CellGroup(str(engine.title)) {
            ServiceKeyRows(setup)
            when (engine) {
                TranslationEngine.DeepL -> TitledField(str(R.string.endpoint), setup::deeplAddress, str(R.string.optional_detected_if_empty), onEnd = setup::commit)
                TranslationEngine.Azure -> TitledField(str(R.string.region), setup::region, str(R.string.global_or_your_region), onEnd = setup::commit)
                else -> {
                    TitledField(str(R.string.endpoint), setup::address, "https://", onEnd = setup::commit)
                    TitledField(str(R.string.model), setup::model, str(R.string.model_name), onEnd = setup::commit)
                }
            }
        }
    }
    CellGroup {
        Unfolding(setup.engine == TranslationEngine.Ai && !setup.hasKey && !setup.isSwitching) { AiHintCell() }
        ServiceCheckRows(str(R.string.test_translation), setup)
        ClearCell()
    }
}

@Composable
private fun ClearCell() {
    var isClearing by remember { mutableStateOf(false) }
    ActionCell(str(R.string.clear_cached_translations), !isClearing, onClick = {
        isClearing = true
        app.attempt {
            try {
                val count = app.core.clearTranslations()
                app.toasts.show(if (count == 0) text(R.string.no_cached_translations) else pluralText(R.plurals.translations_cleared, count, count), R.drawable.ic_delete)
            } finally {
                isClearing = false
            }
        }
    }) { if (isClearing) Spinner() }
}

/** Languages in their own words. */
object LanguageNames {
    private val codes = listOf("zh-CN", "zh-TW", "en", "ja", "ko", "fr", "de", "es", "pt", "it", "ru", "nl", "pl", "ar", "uk", "id", "ca")

    /** Those mail can be translated into. */
    val targets by lazy { codes.map { it to of(it) } }

    /** Those the app speaks, by the names Android has for them. */
    val interfaces = listOf("zh-Hans", "zh-Hant", "en", "ja", "fr", "es")

    fun of(code: String): String = when (code) {
        "zh-CN", "zh-Hans" -> "简体中文"
        "zh-TW", "zh-Hant" -> "繁體中文"
        else -> Locale.forLanguageTag(code).let { it.getDisplayLanguage(it).replaceFirstChar { letter -> letter.titlecase(it) } }
    }
}
