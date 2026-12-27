package app.waftmail.features.settings.services

import androidx.annotation.StringRes
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.waftmail.R
import app.waftmail.core.AiTestResult
import app.waftmail.core.CoreText
import app.waftmail.core.DecisionConfig
import app.waftmail.core.SaveDecisionConfigRequest
import app.waftmail.stores.app
import java.net.URI
import kotlinx.coroutines.CoroutineScope

/** A service with a small, quick model that sorts the inbox. */
class SortingService(
    val id: String, @param:StringRes val name: Int, val model: String = "",
    /** How it is spoken to: [DECISIONS], made for this, or [CHAT]. */
    val speech: String = CHAT,
    val keys: KeySource? = null,
) {
    /** The addresses of the others are known. */
    val takesAddress get() = id == ALIYUN || id == CUSTOM

    companion object {
        const val DECISIONS = "systemone"
        const val CHAT = "chat"
        const val ALIYUN = "aliyun"
        const val CUSTOM = "custom"

        val all = listOf(
            SortingService("jev", R.string.jev, "jev-latest", DECISIONS, KeySource(R.string.typesafe, "https://console.typesafe.ai/")),
            SortingService(
                ALIYUN, R.string.alibaba_cloud, "decision-model", DECISIONS,
                KeySource(R.string.alibaba_cloud, "https://bailian.console.aliyun.com/cn-beijing/model/settings/api-key"),
            ),
            SortingService("tencent", R.string.tencent_cloud, "hy4-flash", keys = KeySource(R.string.tencent_cloud, "https://console.cloud.tencent.com/tokenhub/apikey")),
            SortingService(CUSTOM, R.string.custom),
        )

        fun of(id: String) = all.firstOrNull { it.id == id } ?: all[0]
    }
}

/** The model that sorts the inbox, and which of its judgements are wanted. */
class SortingSetup(
    scope: CoroutineScope = app.scope, private val load: suspend () -> DecisionConfig = app.core::decisionConfig,
    private val keep: suspend (SaveDecisionConfigRequest) -> DecisionConfig = app.core::saveDecisionConfig,
    private val test: suspend (SaveDecisionConfigRequest) -> AiTestResult = app.core::testDecision,
) : ServiceSetup(scope) {
    enum class Feature { Reply, Categories, SendCheck, Phishing }

    /** What is filled in for a service. */
    data class Fields(
        /** What the user typed, not the full address made of it. */
        val address: String = "",
        val model: String,
        val speech: String,
    ) {
        companion object {
            fun of(service: SortingService) = Fields(model = service.model, speech = service.speech)

            fun of(config: DecisionConfig): Fields {
                val service = SortingService.of(config.provider)
                val fields = of(service).let { if (config.model.isEmpty()) it else it.copy(model = config.model) }
                return when (service.id) {
                    SortingService.CUSTOM -> fields.copy(address = config.baseUrl, speech = config.protocol)
                    SortingService.ALIYUN -> fields.copy(address = host(config.baseUrl)?.takeIf { it.endsWith(".maas.aliyuncs.com") }.orEmpty())
                    else -> fields
                }
            }

            private fun host(address: String) = runCatching { URI(address).host?.lowercase() }.getOrNull()
        }
    }

    var isOn by mutableStateOf(false)
        private set
    var features by mutableStateOf(Feature.entries.toSet())
        private set
    var service by mutableStateOf(SortingService.all[0])
        private set
    var fields by mutableStateOf(Fields.of(SortingService.all[0]))
        private set
    var address: String
        get() = fields.address
        set(value) {
            fields = fields.copy(address = value)
        }
    var model: String
        get() = fields.model
        set(value) {
            fields = fields.copy(model = value)
        }
    private var saved by mutableStateOf<DecisionConfig?>(null)

    /** What was typed for the services looked at during this visit. */
    private val typed = HashMap<String, Fields>()

    override suspend fun read() {
        val config = load()
        saved = config
        service = SortingService.of(config.provider)
        fields = Fields.of(config)
        revert()
    }

    override val hasKey get() = saved?.let { it.hasApiKey && it.provider == service.id } ?: false
    override val missing get() = if (service.takesAddress && address.isEmpty()) R.string.address_missing else if (model.isEmpty()) R.string.model_missing else null
    override val isChanged get() = saved?.let { service.id != it.provider || fields != Fields.of(it) } ?: false
    override val canSave get() = !service.takesAddress || address.isNotEmpty()

    override fun tidy() {
        address = address.trim()
        model = model.trim().ifEmpty { service.model }
    }

    private fun request(service: String, fields: Fields, key: String?) = SaveDecisionConfigRequest(
        isOn, service, fields.address, fields.model, fields.speech,
        Feature.Reply in features, Feature.Categories in features, Feature.SendCheck in features, Feature.Phishing in features, key,
    )

    override fun save(key: String?): suspend () -> Unit {
        // Until the address of the new service is filled in, the one kept so far stays.
        val stays = if (canSave) null else saved
        val request = if (stays == null) request(service.id, fields, key) else request(stays.provider, Fields.of(stays), key)
        return { saved = keep(request) }
    }

    override suspend fun ask(key: String?): ServiceAnswer {
        val result = test(request(service.id, fields, key).copy(enabled = true))
        return ServiceAnswer(result.ok, CoreText.localized(result.message), result.detail, result.latencyMs)
    }

    override fun revert() {
        val saved = saved ?: return
        isOn = saved.enabled
        features = buildSet {
            if (saved.reply) add(Feature.Reply)
            if (saved.categories) add(Feature.Categories)
            if (saved.sendCheck) add(Feature.SendCheck)
            if (saved.phishing) add(Feature.Phishing)
        }
    }

    fun turn(on: Boolean) {
        isOn = on
        store()
    }

    fun want(feature: Feature, on: Boolean) {
        features = if (on) features + feature else features - feature
        store()
    }

    fun choose(id: String) {
        if (id == service.id) return
        typed[service.id] = fields
        forgetTries()
        service = SortingService.of(id)
        fields = typed[id] ?: saved?.takeIf { it.provider == id }?.let { Fields.of(it) } ?: Fields.of(service)
        if (canSave) storeSwitch()
    }

    fun speak(speech: String) {
        if (speech == fields.speech) return
        fields = fields.copy(speech = speech)
        commit()
    }
}
