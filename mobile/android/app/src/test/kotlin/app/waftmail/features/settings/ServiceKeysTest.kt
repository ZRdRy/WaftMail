package app.waftmail.features.settings

import app.waftmail.core.AiConfig
import app.waftmail.core.AiTestResult
import app.waftmail.core.DecisionConfig
import app.waftmail.core.TranslationConfig
import app.waftmail.core.TranslationTestResult
import app.waftmail.features.settings.services.AiSetup
import app.waftmail.features.settings.services.ServiceCheck
import app.waftmail.features.settings.services.ServiceSetup
import app.waftmail.features.settings.services.SortingService
import app.waftmail.features.settings.services.SortingSetup
import app.waftmail.features.settings.services.TranslationEngine
import app.waftmail.features.settings.services.TranslationSetup
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The pages of the real services: which key is kept for what. */
class ServiceKeysTest {
    // As the mail code keeps them: a key belongs to a service at an address.
    private val keys = HashMap<Pair<String, String>, String>()
    private var ai = AiConfig(false, "deepseek", "https://api.deepseek.com/v1", "deepseek-flash", autoAnalyzePhishing = false, hasApiKey = false)
    private var sorting = DecisionConfig(
        false, "jev", "https://api.typesafe.ai/v1", "jev-latest", SortingService.DECISIONS, reply = true, categories = true, sendCheck = true, phishing = true, hasApiKey = false,
    )
    private var translation = TranslationConfig("bing", "", "manual", "", "", "", "", hasApiKey = true)

    /** An empty key removes the one kept. Returns whether there is one now. */
    private fun keep(service: String, address: String, key: String?): Boolean {
        val place = service to address
        if (key != null) if (key.isEmpty()) keys -= place else keys[place] = key
        return place in keys
    }

    private fun aiPage(scope: CoroutineScope) = AiSetup(
        scope, { ai },
        {
            ai = AiConfig(it.enabled, it.providerPreset, it.baseUrl, it.model, it.autoAnalyzePhishing, keep(it.providerPreset, it.baseUrl, it.apiKey))
            ai
        },
        { AiTestResult(true, "", "", 5) },
    )

    private fun sortingPage(scope: CoroutineScope) = SortingSetup(
        scope, { sorting },
        {
            // The name of a workspace is enough.
            val address = if (it.provider == SortingService.ALIYUN && '.' !in it.baseUrl) "https://${it.baseUrl}.cn-beijing.maas.aliyuncs.com/v1" else it.baseUrl
            sorting = DecisionConfig(it.enabled, it.provider, address, it.model, it.protocol, it.reply, it.categories, it.sendCheck, it.phishing, keep(it.provider, address, it.apiKey))
            sorting
        },
        { AiTestResult(true, "", "", 5) },
    )

    private fun translationPage(scope: CoroutineScope) = TranslationSetup(
        scope, { translation },
        {
            val hasKey = keep(it.provider, "", it.apiKey) || !TranslationEngine.of(it.provider).takesKey
            translation = TranslationConfig(it.provider, it.targetLanguage, it.autoTranslate, it.deeplEndpoint, it.microsoftRegion, it.customBaseUrl, it.customModel, hasKey)
            translation
        },
        { TranslationTestResult(true, "", message = "", latencyMs = 5) },
    )

    private fun <T : ServiceSetup> visit(page: (CoroutineScope) -> T, act: suspend (T) -> Unit) = runBlocking {
        val setup = page(this)
        setup.appear()
        act(setup)
    }

    private suspend fun until(happened: () -> Boolean) = withTimeout(5_000) { while (!happened()) delay(5) }

    private suspend fun ServiceSetup.paste(words: String) {
        key = words
        commit()
        until { key.isEmpty() && hasKey }
    }

    @Test fun `each service keeps its own key`() = visit(::aiPage) { setup ->
        setup.choose("openai")
        assertEquals("https://api.openai.com/v1", setup.address)
        until { !setup.isSwitching }
        assertFalse(setup.hasKey)
        setup.paste("sample-openai")

        setup.choose("gemini")
        until { !setup.isSwitching }
        assertFalse(setup.hasKey)
        setup.choose("openai")
        until { !setup.isSwitching }
        assertTrue(setup.hasKey)
        assertEquals(Triple("openai", setup.model, true), Triple(ai.providerPreset, ai.model, ai.hasApiKey))
    }

    @Test fun `a key is not sent to another address`() = visit(::aiPage) { setup ->
        setup.choose("siliconflow")
        until { !setup.isSwitching }
        setup.paste("sample-silicon")

        setup.address = "https://proxy.example/v1"
        setup.commit()
        until { !setup.hasKey }
        assertEquals("https://proxy.example/v1", ai.baseUrl)
        assertNotEquals("There is no key to try it with", ServiceCheck.Trying, setup.check)

        // Left empty, the address is that of the service again, and so is the key.
        setup.address = ""
        setup.commit()
        until { setup.hasKey }
        assertEquals("https://api.siliconflow.cn/v1", setup.address)
    }

    @Test fun `a service of one's own is kept once it has an address`() = visit(::aiPage) { setup ->
        setup.choose("custom")
        assertNotNull(setup.gap)
        setup.reviewMail(true)
        assertTrue(setup.store().await())
        assertTrue(ai.autoAnalyzePhishing)
        assertEquals("A switch does not drop the service in use", "deepseek", ai.providerPreset)

        setup.address = " https://llm.example/v1 "
        setup.model = "small"
        setup.commit()
        assertTrue(setup.store().await())
        assertEquals(Triple("custom", "https://llm.example/v1", "small"), Triple(ai.providerPreset, ai.baseUrl, ai.model))

        // It is still there after a look at another one.
        setup.choose("openai")
        setup.choose("custom")
        assertEquals("https://llm.example/v1" to "small", setup.address to setup.model)
        assertTrue(setup.store().await())
    }

    @Test fun `a workspace is shown by its host`() {
        visit(::sortingPage) { setup ->
            setup.choose(SortingService.ALIYUN)
            assertEquals("decision-model", setup.model)
            assertNotNull(setup.gap)
            setup.address = "llm-sample123"
            setup.commit()
            assertTrue(setup.store().await())
        }
        visit(::sortingPage) { again ->
            assertEquals(SortingService.ALIYUN, again.service.id)
            assertEquals("llm-sample123.cn-beijing.maas.aliyuncs.com", again.address)
            assertFalse("Opening the page changes nothing", again.isChanged)
            assertFalse(again.hasKey)
        }
    }

    @Test fun `free engines need no key`() = visit(::translationPage) { setup ->
        setup.choose(TranslationEngine.Google)
        until { !setup.isSwitching }
        assertNull(setup.gap)

        setup.choose(TranslationEngine.DeepL)
        until { !setup.isSwitching }
        assertNotNull(setup.gap)
        setup.paste("sample-deepl")
        assertNull(setup.gap)

        assertTrue(setup.store("").await())
        assertFalse(setup.hasKey)
        assertNotNull(setup.gap)
    }
}
