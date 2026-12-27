package app.waftmail.features.compose.ai

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.AiPolishRequest
import app.waftmail.features.compose.editor.RichTextView
import app.waftmail.features.compose.message.ComposeModel
import app.waftmail.features.compose.text.HtmlCleaner
import app.waftmail.features.compose.text.HtmlText
import app.waftmail.features.compose.text.RichLine
import app.waftmail.features.compose.text.RichText
import app.waftmail.features.compose.text.RichTextReader
import app.waftmail.features.compose.text.html
import app.waftmail.features.compose.text.plainText
import app.waftmail.stores.Route
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.app
import app.waftmail.ui.ButtonKind
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.Medium
import app.waftmail.ui.Selectable
import app.waftmail.ui.Semibold
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.Text
import app.waftmail.ui.TextButton
import app.waftmail.ui.WideButton
import app.waftmail.ui.aboveKeyboard
import app.waftmail.ui.colors
import app.waftmail.ui.str
import app.waftmail.ui.text
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/**
 * The AI's version of the text next to the writer's own. Nothing changes in the message until it is taken
 * over.
 */
@Composable
internal fun PolishSheet(model: ComposeModel, polish: Polish) = Column(Modifier.aboveKeyboard()) {
    val sheet = LocalSheet.current
    val version = remember { PolishedText(model, polish) }
    DisposableEffect(version) {
        version.write()
        onDispose(version::stop)
    }
    fun take(isAdded: Boolean) {
        version.take(isAdded)
        sheet?.close()
    }
    SheetHeader(str(polish.title))
    Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(start = 22.dp, end = 22.dp, bottom = 12.dp)) {
        Heading(str(R.string.revised))
        Box(Modifier.padding(bottom = 18.dp)) { New(model, version) }
        Heading(str(R.string.original_3))
        Selectable { Text(model.editor.text.plainText, size = 16.sp, color = colors.ink3, lineSpacing = 6f) }
    }
    val isReady = !version.isWriting && version.problem == null
    Row(Modifier.padding(start = 16.dp, end = 16.dp, top = 10.dp, bottom = 12.dp), Arrangement.spacedBy(8.dp)) {
        WideButton(str(R.string.retry_2), Modifier.weight(1f), ButtonKind.Soft, isEnabled = isReady) { version.write(again = true) }
        WideButton(str(R.string.append), Modifier.weight(1f), ButtonKind.Soft, isEnabled = isReady) { take(isAdded = true) }
        WideButton(str(R.string.replace), Modifier.weight(1f), isEnabled = isReady) { take(isAdded = false) }
    }
}

@Composable
private fun Heading(words: String) = Text(words, Modifier.padding(bottom = 5.dp).semantics { heading() }, 13.sp, color = colors.ink3)

@Composable
private fun New(model: ComposeModel, version: PolishedText) {
    val problem = version.problem
    if (problem != null) {
        return Column(Modifier.padding(vertical = 6.dp)) {
            Text(problem.words, size = 15.sp, color = colors.ink2)
            TextButton(if (problem.needsSettings) str(R.string.set_up) else str(R.string.retry), size = 15f, weight = Semibold) {
                if (problem.needsSettings) version.openSettings() else version.write()
            }
        }
    }
    Column(Modifier.fillMaxWidth()) {
        val subject = version.subject
        if (!subject.isNullOrEmpty() && subject != model.subject) {
            Text(str(R.string.suggested_subject, subject), Modifier.padding(bottom = 8.dp).background(colors.wash, RoundedCornerShape(12.dp)).padding(horizontal = 12.dp, vertical = 6.dp), 14.sp, Medium)
        }
        RichTextView(version.text, Modifier.fillMaxWidth().heightIn(min = 50.dp), zoom = 16f / 17, isWriting = version.isWriting)
    }
}

/** One text being rewritten, shown while it is written. */
@Stable
private class PolishedText(private val model: ComposeModel, private val polish: Polish) {
    var text by mutableStateOf(RichText())
        private set
    var subject by mutableStateOf<String?>(null)
        private set
    var isWriting by mutableStateOf(false)
        private set
    var problem by mutableStateOf<AiProblem?>(null)
        private set
    private var requestId: String? = null
    private var typed: TypedText? = null

    fun write(again: Boolean = false) {
        if (isWriting) return
        val id = UUID.randomUUID().toString()
        val own = model.editor.text
        requestId = id
        problem = null
        subject = null
        text = RichText()
        isWriting = true
        val typed = TypedText { text = RichText.plain(it) }
        this.typed = typed
        val request = AiPolishRequest(
            subject = model.subject, draftHtml = own.html, draftText = HtmlText.trimmed(own.plainText), action = polish.action,
            customInstruction = if (again) text(R.string.try_a_different_wording) else "", tone = "professional",
        )
        app.scope.launch {
            try {
                val answer = AiStream.follow({ typed.text = AiStream.readable(it) }) { app.core.polish(request, id, it) }
                typed.finish()
                if (requestId != id) return@launch
                text = RichTextReader.read(HtmlCleaner.editor.clean(answer.revisedHtml))
                subject = answer.revisedSubject
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                if (requestId != id) return@launch
                typed.stop()
                problem = AiProblem.of(error)
            }
            requestId = null
            isWriting = false
        }
    }

    /** Goes to where the service is set up. After that it is worth another try. */
    fun openSettings() {
        problem = problem?.copy(needsSettings = false)
        app.router.push(Route.Settings(SettingsPage.Ai))
    }

    fun stop() {
        typed?.stop()
        val id = requestId ?: return
        requestId = null
        app.scope.launch { runCatching { app.core.cancelAi(id) } }
    }

    /** Puts it in the place of the writer's text, or below that. */
    fun take(isAdded: Boolean) {
        val own = model.editor.text
        val ownSubject = model.subject
        model.editor.replace(if (isAdded) RichText(own.trimmedEnd.lines + RichLine() + text.lines) else text)
        if (!isAdded) subject?.takeIf { it.isNotEmpty() }?.let { model.subject = it }
        app.toasts.show(if (isAdded) text(R.string.added_to_the_message) else text(R.string.text_replaced), R.drawable.ic_auto_awesome) {
            model.editor.replace(own)
            model.subject = ownSubject
        }
    }
}
