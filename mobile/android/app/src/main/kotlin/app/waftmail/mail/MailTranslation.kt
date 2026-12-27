package app.waftmail.mail

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.waftmail.R
import app.waftmail.core.CoreText
import app.waftmail.core.TranslateSegmentsRequest
import app.waftmail.stores.Route
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.app
import app.waftmail.ui.Haptic
import app.waftmail.ui.text
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * The translation of one message, in place and paragraph by paragraph; if wanted, on a second page beside
 * it as well.
 */
@Stable
class MailTranslation(val mail: MailBody) {
    sealed interface State {
        data object Original : State
        data object Working : State
        data class Translated(val service: String) : State
    }

    var state by mutableStateOf<State>(State.Original)
        private set

    /** The language the mail is written in, when that is not the reader's own. */
    var language by mutableStateOf<String?>(null)
        private set
    var target by mutableStateOf("")
        private set
    var subject by mutableStateOf<String?>(null)
        private set

    private var work: Job? = null
    private var beside: MailBody? = null

    /** What came of the paragraphs so far, for pages that are drawn later. */
    private val known = HashMap<String, String?>()
    private val pages get() = listOfNotNull(mail, beside)

    /** Finds out whether there is something to translate, once the body is there. */
    suspend fun look() {
        if (language != null || mail.phase != MailBody.Phase.Ready) return
        val config = runCatching { app.core.translationConfig() }.getOrNull() ?: return
        target = Languages.target(config)
        val text = mail.message.subject + "\n" + mail.content.text
        if (text.count(Char::isLetter) < 18) return
        val written = Languages.of(text)?.takeUnless { Languages.isSame(it, target) } ?: return
        language = written
        // Junk is not handed to anybody unasked.
        if (config.autoTranslate == "always" && state == State.Original && !mail.message.isSpam) translate()
    }

    fun translate() {
        if (state != State.Original) return
        state = State.Working
        work = app.scope.launch {
            try {
                state = State.Translated(run())
            } catch (error: Exception) {
                if (error is CancellationException) throw error
                for (page in pages) page.showOriginal()
                subject = null
                state = State.Original
                if (app.isOffline) return@launch app.toasts.show(error)
                Haptic.warning()
                app.toasts.show(error.message.orEmpty(), R.drawable.ic_error, 7.0, text(R.string.translation_settings)) { openSettings() }
            }
        }
    }

    fun showOriginal() {
        work?.cancel()
        subject = null
        state = State.Original
        app.scope.launch { for (page in pages) page.showOriginal() }
    }

    /** The page was drawn anew, as when the appearance changes: its paragraphs are found again. */
    suspend fun putBack() = show(mail)

    /** Shows the translation on a page that was just drawn, as far as it has come, and from then on all that follows. */
    suspend fun show(page: MailBody) {
        if (page !== mail) beside = page
        if (state == State.Original) return
        // To the end, even if whoever asked is gone by then: paragraphs that were found would go on waiting.
        withContext(NonCancellable) {
            page.paragraphs(target)
            page.place(known)
        }
    }

    private suspend fun run(): String = coroutineScope {
        // It may have been chosen anew since the mail was opened.
        target = Languages.target(app.core.translationConfig())
        val title = async { translatedSubject() }
        known.clear()
        val paragraphs = mail.paragraphs(target)
        beside?.paragraphs(target)
        var service = ""
        for (batch in paragraphs.chunked(30)) {
            val answer = app.core.translate(TranslateSegmentsRequest(mail.message.id, target, batch, forceRefresh = false))
            val found = batch.withIndex().associate { (number, paragraph) -> paragraph to answer.translations.getOrNull(number) }
            known += found
            for (page in pages) page.place(found)
            service = CoreText.localized(answer.providerLabel)
        }
        subject = title.await()
        service
    }

    private suspend fun translatedSubject(): String? {
        val message = mail.message
        if (message.subject.isEmpty()) return null
        val request = TranslateSegmentsRequest("${message.threadId}:subject", target, listOf(message.subject), forceRefresh = false)
        return runCatching { app.core.translate(request) }.getOrNull()?.translations?.firstOrNull()?.trim()
    }

    companion object {
        fun openSettings() = app.router.push(Route.Settings(SettingsPage.Translation))
    }
}
