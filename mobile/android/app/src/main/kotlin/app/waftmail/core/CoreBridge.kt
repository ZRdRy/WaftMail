package app.waftmail.core

import android.content.Context
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.CancellableContinuation
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.ReceiveChannel
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlinx.serialization.DeserializationStrategy
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/** Why a call to the mail code failed. */
class CoreError(
    /** In the mail code's own (Chinese) words; [message] translates it. */
    val words: String,
    /** Set for the AI calls: what went wrong and what can be done about it. */
    val ai: AiFailure? = null,
) : Exception(words) {
    override val message get() = CoreText.localized(words)
}

/** Why the mailbox could not be opened. */
@Serializable
data class StartupIssue(val stage: String, val detail: String)

/** How the mail code is started. */
@Serializable
data class CoreOptions(
    val dataDir: String,
    /** Where saved attachments and exports go. */
    val filesDir: String,
    val language: String,
    /** The fictional mailbox (not in release builds). */
    val demo: Boolean = false,
    /** `null` keeps passwords in memory only. */
    val keychainService: String? = null,
    val backgroundSync: Boolean = true,
)

/** The JSON of the mail code. What is `null` is left out, and what is new to this app is passed over. */
val CoreJson = Json {
    ignoreUnknownKeys = true
    explicitNulls = false
    encodeDefaults = true
}

/**
 * The one connection to the mail code: JSON calls out, answers and events back. Answers are read on
 * the thread they arrive on, so nothing of that is left for the interface.
 */
object CoreBridge {
    private const val RESULT = 0
    private const val PARTIAL = 2
    private const val EVENT = 3

    private class Call(val answer: CancellableContinuation<Any?>, val type: DeserializationStrategy<*>, val partial: ((String) -> Unit)?)

    private val lastId = AtomicLong()
    private val calls = ConcurrentHashMap<Long, Call>()
    private val reports = Channel<CoreEvent>(Channel.UNLIMITED)

    /** Calls made before the mailbox is open wait for it. */
    private val opened = CompletableDeferred<Unit>()

    /** What the mail code reports on its own: new mail, sync progress, changed data. One reader. */
    val events: ReceiveChannel<CoreEvent> get() = reports

    /** Opens the mailbox, and returns why it could not. Upgrading an older one takes a moment. */
    suspend fun start(context: Context, options: () -> CoreOptions): StartupIssue? = withContext(Dispatchers.IO) {
        val issue = Native.start(context.applicationContext, CoreJson.encodeToString(options()).toByteArray())
        if (issue == null) {
            opened.complete(Unit)
            return@withContext null
        }
        val text = issue.decodeToString()
        runCatching { CoreJson.decodeFromString<StartupIssue>(text) }.getOrElse { StartupIssue("", text) }
    }

    /**
     * Runs [method] and returns its answer. [partial] receives the text so far of an answer that is
     * written bit by bit, on a thread of the mail code.
     */
    @Suppress("UNCHECKED_CAST")
    suspend fun <T> call(method: String, params: String, type: DeserializationStrategy<T>, partial: ((String) -> Unit)? = null): T {
        opened.await()
        return suspendCancellableCoroutine { answer ->
            val id = lastId.incrementAndGet()
            calls[id] = Call(answer as CancellableContinuation<Any?>, type, partial)
            answer.invokeOnCancellation { calls.remove(id) }
            Native.call(id, method, params.toByteArray())
        }
    }

    internal fun receive(kind: Int, id: Long, json: ByteArray) {
        val text = json.decodeToString()
        when (kind) {
            EVENT -> CoreEvent.read(text)?.let(reports::trySend)
            PARTIAL -> calls[id]?.partial?.invoke(CoreJson.decodeFromString<String>(text))
            else -> {
                val call = calls.remove(id) ?: return
                if (kind != RESULT) return call.answer.resumeWithException(error(text))
                runCatching { CoreJson.decodeFromString(call.type, text) }
                    .fold({ call.answer.resume(it) }, { call.answer.resumeWithException(it) })
            }
        }
    }

    private fun error(json: String): CoreError {
        runCatching { CoreJson.decodeFromString<AiFailure>(json) }.onSuccess { return CoreError(it.message, it) }
        return CoreError(runCatching { CoreJson.decodeFromString<String>(json) }.getOrDefault(json))
    }
}
