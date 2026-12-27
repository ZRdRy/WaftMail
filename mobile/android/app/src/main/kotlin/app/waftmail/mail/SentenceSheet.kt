package app.waftmail.mail

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.CoreError
import app.waftmail.core.CoreText
import app.waftmail.core.TranslateSegmentsRequest
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.SheetSize
import app.waftmail.stores.app
import app.waftmail.system.Clipboard
import app.waftmail.ui.ButtonKind
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.Selectable
import app.waftmail.ui.SheetFooter
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.Spinner
import app.waftmail.ui.Text
import app.waftmail.ui.TextButton
import app.waftmail.ui.WideButton
import app.waftmail.ui.colors
import app.waftmail.ui.sheetBottom
import app.waftmail.ui.str
import app.waftmail.ui.text
import kotlinx.coroutines.CancellationException

/** A few words selected in a mail, to translate. [target]: the language; without one, that of the settings. */
data class Sentence(val text: String, val messageId: String, val target: String? = null) {
    fun present() = app.router.present(SheetRoute.Own("sentence", SheetSize.Medium) { SentenceSheet(this) })
}

private sealed interface Answer {
    data object Waiting : Answer
    data class Text(val text: String, val source: String) : Answer
    data class Failed(val reason: String) : Answer
}

@Composable
private fun SentenceSheet(sentence: Sentence) {
    val sheet = LocalSheet.current
    var answer by remember { mutableStateOf<Answer>(Answer.Waiting) }
    var attempt by remember { mutableIntStateOf(0) }
    val written by produceState<String?>(null) { value = Languages.name(Languages.of(sentence.text)) }
    LaunchedEffect(attempt) {
        answer = Answer.Waiting
        answer = translate(sentence)
    }
    Column(Modifier.fillMaxSize()) {
        SheetHeader(str(R.string.translate))
        Selectable(Modifier.weight(1f)) {
            Column(Modifier.verticalScroll(rememberScrollState()).fillMaxWidth().padding(horizontal = 24.dp).padding(bottom = 14.dp)) {
                written?.let { Text(it, Modifier.padding(bottom = 4.dp), size = 13.sp, color = colors.ink3) }
                Text(sentence.text, color = colors.ink2, lineSpacing = 5f)
                Box(Modifier.padding(vertical = 16.dp).fillMaxWidth().height(1.dp).background(colors.hairline))
                Result(answer) { attempt += 1 }
            }
        }
        SheetFooter {
            WideButton(str(R.string.copy_translation), kind = ButtonKind.Soft, isEnabled = answer is Answer.Text) {
                Clipboard.put((answer as? Answer.Text ?: return@WideButton).text)
                app.toasts.show(text(R.string.translation_copied))
                sheet?.close()
            }
        }
        Box(Modifier.sheetBottom())
    }
}

@Composable
private fun Result(answer: Answer, retry: () -> Unit) {
    when (answer) {
        Answer.Waiting -> Box(Modifier.fillMaxWidth().height(60.dp), Alignment.Center) { Spinner() }
        is Answer.Text -> {
            Text(answer.source, Modifier.padding(bottom = 4.dp), size = 13.sp, color = colors.ink3)
            Text(answer.text, lineSpacing = 5f)
        }
        is Answer.Failed -> {
            Text(answer.reason, size = 15.sp, color = colors.ink2)
            Row(Modifier.height(44.dp), Arrangement.spacedBy(24.dp), Alignment.CenterVertically) {
                TextButton(str(R.string.retry), size = 15f, onClick = retry)
                if (!app.isOffline) TextButton(str(R.string.translation_settings), size = 15f, onClick = MailTranslation::openSettings)
            }
        }
    }
}

private suspend fun translate(sentence: Sentence): Answer = try {
    val target = sentence.target ?: Languages.target(app.core.translationConfig())
    val response = app.core.translate(TranslateSegmentsRequest(sentence.messageId, target, listOf(sentence.text), forceRefresh = false))
    val text = response.translations.firstOrNull().orEmpty().ifEmpty { throw CoreError(text(R.string.translation_failed_try_again)) }
    Answer.Text(text, listOfNotNull(Languages.name(target), CoreText.localized(response.providerLabel)).joinToString(" · "))
} catch (error: CancellationException) {
    throw error
} catch (error: Exception) {
    Answer.Failed(error.message.orEmpty())
}
