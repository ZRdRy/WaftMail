package app.waftmail.features.settings.services

import androidx.annotation.StringRes
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.waftmail.R
import app.waftmail.core.AiConfig
import app.waftmail.core.AiProviderConfig
import app.waftmail.core.AiTestResult
import app.waftmail.core.CoreText
import app.waftmail.core.SaveAiConfigRequest
import app.waftmail.stores.app
import kotlinx.coroutines.CoroutineScope

/** Who hands out the keys of a service, and where. */
class KeySource(@param:StringRes val name: Int, val page: String)

/** A service with a model that reads and writes mail, and what to fill in for it. */
class AiService(val id: String, @param:StringRes val name: Int, val address: String = "", val model: String = "", val keys: KeySource? = null) {
    companion object {
        val all = listOf(
            AiService(
                "deepseek", R.string.deepseek, "https://api.deepseek.com/v1", "deepseek-flash",
                KeySource(R.string.deepseek, "https://platform.deepseek.com/api_keys"),
            ),
            AiService("openai", R.string.openai, "https://api.openai.com/v1", "gpt-6-luna", KeySource(R.string.openai, "https://platform.openai.com/api-keys")),
            AiService(
                "anthropic", R.string.claude, "https://api.anthropic.com/v1", "claude-haiku-5-5",
                KeySource(R.string.claude, "https://platform.claude.com/settings/keys"),
            ),
            AiService(
                "gemini", R.string.gemini, "https://generativelanguage.googleapis.com/v1beta/openai", "gemini-3.8-flash",
                KeySource(R.string.google_ai_studio, "https://aistudio.google.com/apikey"),
            ),
            AiService("openrouter", R.string.openrouter, "https://openrouter.ai/api/v1", "openai/gpt-6-luna", KeySource(R.string.openrouter, "https://openrouter.ai/keys")),
            AiService(
                "siliconflow", R.string.siliconflow, "https://api.siliconflow.cn/v1", "deepseek-ai/DeepSeek-V4-Flash",
                KeySource(R.string.siliconflow, "https://cloud.siliconflow.cn/account/ak"),
            ),
            AiService("custom", R.string.custom),
        )

        /** Any service this app does not list is one of the user's own. */
        fun of(id: String) = all.firstOrNull { it.id == id } ?: all.last()
    }
}

/** The AI service, and what else is chosen beside it. */
class AiSetup(
    scope: CoroutineScope = app.scope, private val load: suspend () -> AiConfig = app.core::aiConfig,
    private val keep: suspend (SaveAiConfigRequest) -> AiConfig = app.core::saveAiConfig,
    private val test: suspend (SaveAiConfigRequest) -> AiTestResult = app.core::testAi,
) : ServiceSetup(scope) {
    var isOn by mutableStateOf(false)
        private set
    var reviewsMail by mutableStateOf(false)
        private set
    var service by mutableStateOf(AiService.all[0])
        private set
    var model by mutableStateOf("")
    var address by mutableStateOf("")
    private var saved by mutableStateOf<AiConfig?>(null)

    private val profiles = mutableMapOf<String, AiProviderConfig>()

    override suspend fun read() {
        val config = load()
        saved = config
        service = AiService.of(config.providerPreset)
        address = config.baseUrl
        model = config.model
        profiles.clear()
        profiles.putAll(config.providerConfigs)
        profiles[service.id] = AiProviderConfig(address, model, config.extraBody, config.thinkingEnabled)
        revert()
    }

    override val hasKey get() = saved?.let { it.hasApiKey && it.providerPreset == service.id } ?: false
    override val missing get() = if (address.isEmpty()) R.string.address_missing else if (model.isEmpty()) R.string.model_missing else null
    override val isChanged get() = saved?.let { Triple(service.id, address, model) != Triple(it.providerPreset, it.baseUrl, it.model) } ?: false
    override val canSave get() = address.isNotEmpty()

    override fun tidy() {
        address = address.trim().ifEmpty { service.address }
        model = model.trim().ifEmpty { service.model }
    }

    private fun request(key: String?) = SaveAiConfigRequest(
        isOn, service.id, address, model, reviewsMail, key,
        extraBody = profiles[service.id]?.extraBody,
        thinkingEnabled = profiles[service.id]?.thinkingEnabled ?: false,
    )

    override fun save(key: String?): suspend () -> Unit {
        // Until the address of the new service is filled in, the one kept so far stays.
        val stays = if (canSave) null else saved
        val request = if (stays == null) request(key) else request(key).copy(
            providerPreset = stays.providerPreset, baseUrl = stays.baseUrl, model = stays.model,
            extraBody = stays.extraBody, thinkingEnabled = stays.thinkingEnabled,
        )
        return { saved = keep(request) }
    }

    override suspend fun ask(key: String?): ServiceAnswer {
        val result = test(request(key).copy(enabled = true))
        return ServiceAnswer(result.ok, CoreText.localized(result.message), result.detail, result.latencyMs)
    }

    override fun acceptKey() {
        isOn = true
    }

    override fun revert() {
        val saved = saved ?: return
        isOn = saved.enabled
        reviewsMail = saved.autoAnalyzePhishing
    }

    fun turn(on: Boolean) {
        isOn = on
        store()
    }

    fun reviewMail(on: Boolean) {
        reviewsMail = on
        store()
    }

    fun choose(id: String) {
        if (id == service.id) return
        val current = profiles[service.id]
        profiles[service.id] = AiProviderConfig(address, model, current?.extraBody, current?.thinkingEnabled)
        forgetTries()
        service = AiService.of(id)
        val profile = profiles[service.id]
        address = profile?.baseUrl ?: service.address
        model = profile?.model ?: service.model
        if (canSave) storeSwitch()
    }
}
