package app.waftmail.features.settings

import app.waftmail.R
import app.waftmail.features.settings.services.ServiceAnswer
import app.waftmail.features.settings.services.ServiceCheck
import app.waftmail.features.settings.services.ServiceSetup
import java.io.IOException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** How the pages of the AI, translation and sorting services keep what is typed, and try it. */
class ServiceSetupTest {
    /** A service that answers as it is told and writes down what it is asked. */
    private class Stub(scope: CoroutineScope, private var keptKey: String?) : ServiceSetup(scope) {
        var field = "old"
        var keptField = field
            private set
        var accepts = true
        var refusesToSave = false
        var askTakes = 0L

        /** How long each save takes, in turn. */
        var savesTake = emptyList<Long>()
        val log = mutableListOf<String>()

        override val hasKey get() = keptKey != null
        override val isChanged get() = field != keptField
        override val missing get() = if (field.isEmpty()) R.string.address_missing else null
        override val canSave get() = field.isNotEmpty()
        override suspend fun read() {}

        override fun save(key: String?): suspend () -> Unit {
            val field = field
            val takes = savesTake.firstOrNull() ?: 0
            savesTake = savesTake.drop(1)
            return {
                delay(takes)
                if (refusesToSave) throw IOException("没有存下")
                keptField = field
                if (key != null) keptKey = key.ifEmpty { null }
                log += "save $field ${key ?: "–"}"
            }
        }

        override suspend fun ask(key: String?): ServiceAnswer {
            log += "ask ${key ?: "–"}"
            delay(askTakes)
            return ServiceAnswer(accepts, if (accepts) "" else "密钥不对", milliseconds = 12)
        }
    }

    private fun page(key: String? = null, visit: suspend (Stub) -> Unit) = runBlocking {
        val setup = Stub(this, key)
        setup.appear()
        visit(setup)
    }

    private suspend fun until(happened: () -> Boolean) = withTimeout(5_000) { while (!happened()) delay(5) }

    @Test fun `a new key is kept once the service accepts it`() = page { setup ->
        setup.key = " new \n"
        setup.commit()
        assertEquals(ServiceCheck.Trying, setup.check)
        until { setup.check == ServiceCheck.Works(12) }
        assertEquals(listOf("ask new", "save old new"), setup.log)
        assertTrue(setup.key.isEmpty() && setup.hasKey)
    }

    @Test fun `a refused key is not kept unless the user wants it`() = page { setup ->
        setup.accepts = false
        setup.key = "new"
        setup.commit()
        until { setup.check == ServiceCheck.Fails("密钥不对") }
        assertFalse(setup.hasKey)
        setup.commit()
        assertEquals("The same key is not tried again by itself", listOf("ask new"), setup.log)
        setup.keepAnyway()
        until { setup.hasKey && setup.check == null }
        assertTrue(setup.key.isEmpty())
    }

    @Test fun `a changed field is kept, then tried with the key there is`() = page("kept") { setup ->
        setup.commit()
        assertNull("Nothing changed", setup.check)
        setup.field = "new"
        setup.commit()
        until { setup.check == ServiceCheck.Works(12) }
        assertEquals(listOf("save new –", "ask –"), setup.log)
    }

    @Test fun `an unfinished page is neither kept nor tried`() = page("kept") { setup ->
        setup.field = ""
        setup.commit()
        delay(50)
        assertTrue(setup.log.isEmpty())
        assertNotNull(setup.gap)
    }

    @Test fun `a slow save is not overtaken`() = page("kept") { setup ->
        setup.savesTake = listOf(80, 0)
        setup.field = "first"
        setup.store()
        setup.field = "second"
        assertTrue(setup.store().await())
        assertEquals(listOf("save first –", "save second –"), setup.log)
        assertEquals("second", setup.keptField)
    }

    @Test fun `the answer for another service is dropped`() = page { setup ->
        setup.askTakes = 60
        setup.key = "new"
        setup.commit()
        until { setup.log == listOf("ask new") }
        setup.forgetTries()
        delay(120)
        assertNull(setup.check)
        assertFalse(setup.hasKey)
    }

    @Test fun `a refused save is shown`() = page("kept") { setup ->
        setup.refusesToSave = true
        setup.field = "new"
        setup.commit()
        until { setup.check == ServiceCheck.Fails("没有存下") }
        assertEquals("old", setup.keptField)
        assertTrue(setup.log.isEmpty())
    }
}
