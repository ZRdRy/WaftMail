package app.waftmail.features.settings.services

import androidx.annotation.StringRes
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.waftmail.R
import app.waftmail.stores.Question
import app.waftmail.stores.app
import app.waftmail.ui.text
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.async
import kotlinx.coroutines.launch

/** What a service answered when it was tried. */
class ServiceAnswer(
    val ok: Boolean,
    /** What is wrong and how to put it right, in the language of the interface. */
    val message: String,
    /** The service's own words. */
    val detail: String = "",
    val milliseconds: Int = 0,
    /** What it made of a sample text. */
    val sample: String = "",
)

/** How the last try of a service went. */
sealed interface ServiceCheck {
    data object Trying : ServiceCheck
    data class Works(val milliseconds: Int, val sample: String = "") : ServiceCheck
    data class Fails(val message: String, val detail: String = "") : ServiceCheck
}

/**
 * A service the user may bring a key for, as its settings page shows it.
 *
 * Nothing waits for a save button: fields are kept when editing ends. A new key is tried first and kept
 * once the service accepts it; after any other change the key already kept is tried again. Keys go to the
 * mail code and never come back, only whether there is one. What is kept goes on when the page is left.
 */
@Stable
abstract class ServiceSetup(private val scope: CoroutineScope) {
    /** A new key being typed. */
    var key by mutableStateOf("")
    var check by mutableStateOf<ServiceCheck?>(null)
        private set
    var isLoaded by mutableStateOf(false)
        private set

    /** Another service was just chosen: whether there is a key for it is about to be known. */
    var isSwitching by mutableStateOf(false)
        private set
    private var triedKey = ""

    /** Counts the tries, so that the answer to an earlier one is not taken for the latest. */
    private var round = 0
    private var lastSave: Deferred<Boolean>? = null
    private var isShown = false

    // What each service does its own way

    /** A key for the service on the page is kept. */
    abstract val hasKey: Boolean
    open val needsKey: Boolean get() = true

    /** What has to be filled in before the service can be tried, a key aside. */
    @get:StringRes abstract val missing: Int?

    /** A field differs from what is kept. */
    abstract val isChanged: Boolean

    /** The fields are complete enough to be kept. */
    open val canSave: Boolean get() = true

    /** Puts what is kept on the page. */
    protected abstract suspend fun read()

    /** The page shows again: what another page may have changed. */
    protected open suspend fun refresh() {}

    /** Trims the fields and fills in what may be left out. */
    protected open fun tidy() {}

    /** Keeps the page as it is at this moment, once it is its turn. Without a key the one kept stays, an empty one removes it. */
    protected abstract fun save(key: String?): suspend () -> Unit
    protected abstract suspend fun ask(key: String?): ServiceAnswer

    /** A new key is about to be kept. */
    protected open fun acceptKey() {}

    /** Puts back the switches a refused save should have moved. */
    protected open fun revert() {}

    // What the page does

    val typedKey: String get() = key.trim()

    /** What is still missing, as the row that tries the service says it. */
    @get:StringRes
    val gap: Int? get() = missing ?: if (needsKey && !hasKey && !isSwitching && typedKey.isEmpty()) R.string.key_missing else null

    suspend fun appear() {
        isShown = true
        if (isLoaded) return refresh()
        read()
        isLoaded = true
    }

    fun leave() {
        isShown = false
        commit()
    }

    /** Editing ended, or a key was pasted. */
    fun commit() {
        if (!isLoaded) return
        tidy()
        val save = if (isChanged && canSave) store() else null
        if (missing != null) return
        if (typedKey.isNotEmpty() && typedKey != triedKey) {
            tryService()
        } else if (save != null) {
            // Whether a key fits the new address is known once it is kept.
            scope.launch { if (save.await() && hasKey) tryService() }
        }
    }

    /** Asks the service with the key being typed, else the one kept. */
    fun tryService() {
        tidy()
        if (gap != null) return
        val current = ++round
        val typed = typedKey
        triedKey = typed
        check = ServiceCheck.Trying
        scope.launch {
            lastSave?.await()
            if (current != round) return@launch
            val answer = try {
                ask(typed.ifEmpty { null })
            } catch (error: Exception) {
                ServiceAnswer(false, error.message.orEmpty())
            }
            if (current != round) return@launch
            if (!answer.ok) {
                check = ServiceCheck.Fails(answer.message, answer.detail)
                if (!isShown && typed.isNotEmpty()) app.toasts.show(text(R.string.key_not_saved, answer.message), R.drawable.ic_key_off, 6.0)
            } else if (typed.isEmpty() || keep(typed)) {
                check = ServiceCheck.Works(answer.milliseconds, answer.sample)
            }
        }
    }

    /** Keeps a key the service did not accept, such as when it cannot be reached right now. */
    fun keepAnyway() {
        val typed = typedKey
        if (typed.isEmpty()) return
        round += 1
        scope.launch { if (keep(typed)) check = null }
    }

    private suspend fun keep(typed: String): Boolean {
        acceptKey()
        if (!store(typed).await()) return false
        if (typedKey == typed) key = ""
        return true
    }

    fun askToRemoveKey() = app.toasts.ask(
        Question(text(R.string.clear_the_key), text(R.string.to_use_this_service_again_youll), text(R.string.clear_key), isDestructive = true) {
            forgetTries()
            scope.launch { if (store("").await()) app.toasts.show(text(R.string.key_cleared), R.drawable.ic_key_off) }
        },
    )

    /** Another service was chosen: nothing typed or tried belongs to it. */
    fun forgetTries() {
        round += 1
        key = ""
        triedKey = ""
        check = null
    }

    /** Keeps the service just chosen, which also tells whether there is a key for it. */
    protected fun storeSwitch() {
        val save = store()
        isSwitching = true
        scope.launch {
            save.await()
            if (save === lastSave) isSwitching = false
        }
    }

    /** Keeps the page as it is now. Each save waits for the one before, so that none is overtaken. */
    fun store(key: String? = null): Deferred<Boolean> {
        val before = lastSave
        val work = save(key)
        return scope.async {
            before?.await()
            try {
                work()
                kept += 1
                true
            } catch (error: Exception) {
                revert()
                round += 1
                check = ServiceCheck.Fails(error.message.orEmpty())
                if (!isShown) app.toasts.show(error)
                false
            }
        }.also { lastSave = it }
    }

    companion object {
        /** Counts what was kept, for the page that sums it up. */
        var kept by mutableIntStateOf(0)
            private set
    }
}
