package app.waftmail.features.settings.services

import androidx.annotation.StringRes
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.waftmail.R
import app.waftmail.core.CoreText
import app.waftmail.core.SaveTranslationConfigRequest
import app.waftmail.core.TranslationConfig
import app.waftmail.core.TranslationTestResult
import app.waftmail.stores.app
import kotlinx.coroutines.CoroutineScope

/** Who translates the mail. */
enum class TranslationEngine(val id: String, @param:StringRes val title: Int, @param:StringRes val detail: Int, val takesKey: Boolean = false) {
    Bing("bing", R.string.microsoft_translator, R.string.free_no_setup),
    Google("google", R.string.google_translate, R.string.free_no_setup),
    Ai("ai", R.string.current_ai_model, R.string.natural_terminology),
    DeepL("deepl", R.string.deepl, R.string.key_required, true),
    Azure("microsoft", R.string.azure_translator, R.string.key_required, true),
    Custom("custom_llm", R.string.custom_model, R.string.openai_compatible, true);

    companion object {
        fun of(id: String) = entries.firstOrNull { it.id == id } ?: Google
    }
}

/** What mail is translated into, when, and by whom. */
class TranslationSetup(
    scope: CoroutineScope = app.scope, private val load: suspend () -> TranslationConfig = app.core::translationConfig,
    private val keep: suspend (SaveTranslationConfigRequest) -> TranslationConfig = app.core::saveTranslationConfig,
    private val test: suspend (SaveTranslationConfigRequest) -> TranslationTestResult = app.core::testTranslation,
) : ServiceSetup(scope) {
    var engine by mutableStateOf(TranslationEngine.Google)
        private set

    /** A language code; empty follows the interface. */
    var target by mutableStateOf("")
        private set
    var isAutomatic by mutableStateOf(false)
        private set

    /** DeepL's own address is known, but some reach it through another. */
    var deeplAddress by mutableStateOf("")
    var region by mutableStateOf("")
    var address by mutableStateOf("")
    var model by mutableStateOf("")
    private var saved by mutableStateOf<TranslationConfig?>(null)

    override suspend fun read() {
        val config = load()
        saved = config
        deeplAddress = config.deeplEndpoint
        region = config.region
        address = config.customBaseUrl
        model = config.customModel
        revert()
    }

    /** The AI may have been set up meanwhile. */
    override suspend fun refresh() {
        if (engine == TranslationEngine.Ai) saved = load()
    }

    private val TranslationConfig.region get() = microsoftRegion.ifEmpty { EVERYWHERE }

    /** Engines without a key count as having one; for the AI model it says whether the AI is ready. */
    override val hasKey get() = saved?.let { it.hasApiKey && it.provider == engine.id } ?: false
    override val needsKey get() = engine.takesKey
    override val missing
        get() = when (engine) {
            TranslationEngine.Ai -> if (hasKey || isSwitching) null else R.string.ai_isnt_set_up_yet
            TranslationEngine.Custom -> if (address.isEmpty()) R.string.address_missing else if (model.isEmpty()) R.string.model_missing else null
            else -> null
        }
    override val isChanged
        get() = saved?.let { listOf(deeplAddress, region, address, model) != listOf(it.deeplEndpoint, it.region, it.customBaseUrl, it.customModel) } ?: false

    override fun tidy() {
        deeplAddress = deeplAddress.trim()
        region = region.trim().ifEmpty { EVERYWHERE }
        address = address.trim()
        model = model.trim()
    }

    private fun request(key: String?) =
        SaveTranslationConfigRequest(engine.id, target, if (isAutomatic) "always" else "manual", deeplAddress, region, address, model, key)

    override fun save(key: String?): suspend () -> Unit {
        val request = request(key)
        return { saved = keep(request) }
    }

    override suspend fun ask(key: String?): ServiceAnswer {
        val result = test(request(key))
        return ServiceAnswer(result.ok, CoreText.localized(result.message), milliseconds = result.latencyMs, sample = result.translatedSample)
    }

    override fun revert() {
        val saved = saved ?: return
        engine = TranslationEngine.of(saved.provider)
        target = saved.targetLanguage
        isAutomatic = saved.autoTranslate == "always"
    }

    fun choose(engine: TranslationEngine) {
        if (engine == this.engine) return
        tidy()
        forgetTries()
        this.engine = engine
        storeSwitch()
    }

    fun translateInto(target: String) {
        this.target = target
        store()
    }

    fun translateAlways(on: Boolean) {
        isAutomatic = on
        store()
    }

    private companion object {
        const val EVERYWHERE = "global"
    }
}
