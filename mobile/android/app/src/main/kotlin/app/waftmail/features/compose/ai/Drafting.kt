package app.waftmail.features.compose.ai

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.waftmail.R
import app.waftmail.core.AiPolishRequest
import app.waftmail.core.AiReplyRequest
import app.waftmail.core.MessageDetail
import app.waftmail.features.compose.editor.EditorHistory.Change
import app.waftmail.features.compose.message.ComposeModel
import app.waftmail.features.compose.page.goTo
import app.waftmail.features.compose.text.HtmlCleaner
import app.waftmail.features.compose.text.HtmlText
import app.waftmail.features.compose.text.RichText
import app.waftmail.features.compose.text.RichTextReader
import app.waftmail.features.compose.text.html
import app.waftmail.features.compose.text.plainText
import app.waftmail.stores.Composition
import app.waftmail.stores.Route
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.aiReply
import app.waftmail.stores.app
import app.waftmail.ui.text
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/**
 * The AI writing into the message: word by word, with the versions it wrote before and the writer's own text
 * among them.
 */
@Stable
class Drafting(private val model: ComposeModel) {
    /** How a version is written again. */
    enum class Revision(val id: String) { Different("different"), Shorter("shorter"), Longer("longer") }

    private sealed interface Task {
        /** An answer to the mail that is replied to. */
        data class Reply(val request: AiReplyRequest) : Task

        /** What the writer asked for in their own words. */
        data class Write(val instruction: String) : Task
    }

    private class Answer(val text: RichText, val subject: String? = null)

    var isWriting by mutableStateOf(false)
        private set
    var problem by mutableStateOf<AiProblem?>(null)
        private set
    var versions by mutableStateOf(emptyList<RichText>())
        private set

    /** The version on the screen. */
    var current by mutableIntStateOf(0)
        private set

    /** The text the AI is writing over. It is what gets kept, until the AI is done. */
    var replaced: RichText? = null
        private set

    /** The bar with the versions is there. */
    val isShown: Boolean get() = isWriting || problem != null || versions.isNotEmpty()

    private var task: Task? = null
    private var lastRevision: Revision? = null
    private var requestId: String? = null
    private var typed: TypedText? = null

    // Asking

    fun reply(message: MessageDetail, wish: Composition.AiReply) {
        task = Task.Reply(
            AiReplyRequest(
                threadId = message.threadId, intent = wish.intent.id, tone = wish.tone?.id.orEmpty(), customInstruction = wish.instruction,
                intentPrompt = wish.intent.prompt, tonePrompt = wish.tone?.prompt.orEmpty(), guidance = app.aiReply.guidance,
                audience = if (wish.all) model.everyone.map { if (it.name.isEmpty()) it.email else "${it.name} <${it.email}>" } else emptyList(),
                previousVersion = "", revision = "",
            ),
        )
        run(null)
    }

    /** Writes what the writer describes, or changes the text that is there as they describe. */
    fun write(instruction: String) {
        task = Task.Write(instruction)
        run(null)
    }

    fun redo(revision: Revision) = run(revision)

    fun retry() = run(lastRevision)

    /** Ends the writing. What is there by then stays, and the text before is one step back. */
    fun stop() {
        val id = requestId ?: return
        requestId = null
        typed?.stop()
        app.scope.launch { runCatching { app.core.cancelAi(id) } }
        finish(model.editor.text.takeUnless { it.isBlank })
    }

    /** The page closes. A text the AI was still writing over comes back. */
    fun leave() {
        if (!isWriting) return
        val before = replaced
        stop()
        if (before == null || before.isBlank) return
        model.editor.replace(before)
        accept()
    }

    /** Goes to where the service is set up. After that it is worth another try. */
    fun openSettings() {
        problem = problem?.copy(needsSettings = false)
        model.goTo(Route.Settings(SettingsPage.Ai))
    }

    /** The bar goes; the version on the screen is the message's text. */
    fun accept() {
        versions = emptyList()
        current = 0
        problem = null
    }

    fun show(version: Int) {
        if (version !in versions.indices || isWriting) return
        rememberText()
        current = version
        model.editor.replace(versions[version])
    }

    // Writing

    private fun run(revision: Revision?) {
        val task = task ?: return
        if (isWriting) return
        lastRevision = revision
        problem = null
        rememberText()
        val id = UUID.randomUUID().toString()
        val editor = model.editor
        val before = editor.text
        replaced = before
        requestId = id
        isWriting = true
        model.keyboard.hide()
        editor.isLocked = true
        editor.history.willChange(Change.Command, 0)
        val typed = TypedText { editor.put(RichText.plain(it)) }
        this.typed = typed
        // It goes on until the answer has ended, even if the page closes before.
        app.scope.launch {
            try {
                val answer = answer(task, revision, id, before) { typed.text = it }
                typed.finish()
                if (requestId != id) return@launch
                requestId = null
                finish(answer.text, answer.subject)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                if (requestId != id) return@launch
                requestId = null
                typed.stop()
                editor.put(before)
                finish(null)
                problem = AiProblem.of(error)
            }
        }
    }

    private suspend fun answer(task: Task, revision: Revision?, id: String, text: RichText, partial: (String) -> Unit): Answer = when (task) {
        is Task.Reply -> {
            val request = if (revision == null) task.request else task.request.copy(previousVersion = text.plainText, revision = revision.id)
            val answer = AiStream.follow(partial) { app.core.writeReply(request, id, it) }
            Answer(RichTextReader.read(HtmlCleaner.editor.clean(answer.htmlBody)))
        }
        is Task.Write -> {
            val (action, instruction) = when (revision) {
                Revision.Shorter, Revision.Longer -> revision.id to ""
                Revision.Different -> "custom" to "${task.instruction}\n${text(R.string.write_it_another_way_clearly_different)}"
                null -> "custom" to task.instruction
            }
            val plain = HtmlText.trimmed(text.plainText)
            val request = AiPolishRequest(
                subject = model.subject, draftHtml = if (plain.isEmpty()) "" else text.html, draftText = plain, action = action,
                customInstruction = instruction, tone = "professional",
            )
            val answer = AiStream.follow({ partial(AiStream.readable(it)) }) { app.core.polish(request, id, it) }
            Answer(RichTextReader.read(HtmlCleaner.editor.clean(answer.revisedHtml)), answer.revisedSubject)
        }
    }

    private fun finish(text: RichText?, subject: String? = null) {
        if (text != null) {
            model.editor.put(text)
            if (versions.lastOrNull() != text) versions += text
            current = versions.size - 1
            if (subject != null && HtmlText.trimmed(model.subject).isEmpty()) model.subject = subject
        }
        typed = null
        replaced = null
        isWriting = false
        model.editor.isLocked = false
        model.touch()
    }

    /** Keeps the text on the screen as a version, with what its writer changed in it. */
    private fun rememberText() {
        val text = model.editor.text
        if (text.isBlank) return
        if (current in versions.indices) {
            versions = versions.toMutableList().also { it[current] = text }
        } else {
            versions = listOf(text)
            current = 0
        }
    }
}
