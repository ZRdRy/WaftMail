package app.waftmail.features.compose.ai

import android.animation.ValueAnimator
import app.waftmail.core.AiFailure
import app.waftmail.core.CoreError
import app.waftmail.features.compose.text.HtmlText
import app.waftmail.stores.app
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Following an answer while the AI writes it. */
object AiStream {
    /** Runs a request and hands on the text so far, in order, on the thread this is called on. */
    suspend fun <T> follow(partial: (String) -> Unit, request: suspend (partial: (String) -> Unit) -> T): T = coroutineScope {
        val texts = Channel<String>(Channel.CONFLATED)
        launch { for (text in texts) partial(text) }
        try {
            request { texts.trySend(it) }
        } finally {
            texts.close()
        }
    }

    /** The words of HTML that is still being written: its last tag or character may be cut off. */
    fun readable(html: String): String = HtmlText.readable(html.replace(cutOff, ""))

    private val cutOff = Regex("&[A-Za-z0-9#]{0,8}$")
}

/** Shows a text that arrives in pieces as if it were typed: it catches up evenly instead of jumping with every piece. */
class TypedText(private val show: (String) -> Unit) {
    /** All that has arrived. */
    var text = ""
        set(value) {
            if (value == field) return
            field = value
            type()
        }
    private var shown = 0
    private var isStopped = false
    private var typing: Job? = null

    /** Waits until everything is on the screen. */
    suspend fun finish() {
        typing?.join()
    }

    /** Nothing more appears, although a last piece may still arrive. */
    fun stop() {
        isStopped = true
        typing?.cancel()
    }

    private fun type() {
        if (isStopped || typing?.isActive == true) return
        typing = app.scope.launch {
            while (shown < text.length) {
                val left = text.length - shown
                shown += if (ValueAnimator.areAnimatorsEnabled()) minOf(left, maxOf(2, left / 10)) else left
                // Not half of a character.
                if (shown < text.length && text[shown].isLowSurrogate()) shown++
                show(text.take(shown))
                delay(40)
            }
        }
    }
}

/** Why the AI could not answer, and what helps. */
data class AiProblem(
    val words: String,
    /** The service has to be set up, or set up differently. */
    val needsSettings: Boolean,
) {
    companion object {
        fun of(error: Exception): AiProblem? {
            val kind = (error as? CoreError)?.ai?.kind
            if (kind == AiFailure.Kind.Cancelled) return null
            return AiProblem(error.message.orEmpty(), kind in settled)
        }

        private val settled = setOf(AiFailure.Kind.Setup, AiFailure.Kind.Key, AiFailure.Kind.Quota, AiFailure.Kind.Model, AiFailure.Kind.Region)
    }
}
