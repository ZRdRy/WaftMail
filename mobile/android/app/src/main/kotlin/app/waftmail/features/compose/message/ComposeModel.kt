package app.waftmail.features.compose.message

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.focus.FocusRequester
import app.waftmail.core.Account
import app.waftmail.core.ComposeRequest
import app.waftmail.core.MessageDetail
import app.waftmail.core.ThreadSummary
import app.waftmail.features.compose.ai.Drafting
import app.waftmail.features.compose.editor.Editor
import app.waftmail.features.compose.keyboard.Keyboard
import app.waftmail.features.compose.page.askForLink
import app.waftmail.features.compose.rules.AddressRules
import app.waftmail.features.compose.rules.Recipient
import app.waftmail.features.compose.rules.ReplyFields
import app.waftmail.features.compose.rules.SendCheck
import app.waftmail.features.compose.text.ComposeBody
import app.waftmail.features.compose.text.HtmlText
import app.waftmail.features.compose.text.KeptOriginal
import app.waftmail.stores.Composition
import app.waftmail.stores.app
import java.util.UUID
import kotlin.properties.ReadWriteProperty
import kotlin.reflect.KProperty
import kotlinx.coroutines.Job
import kotlinx.coroutines.sync.Mutex

/**
 * One message that is being written: who it goes to, its text, its files, and whether it is kept. The page
 * shows it; while the page is closed it waits at the desk.
 */
@Stable
class ComposeModel {
    enum class Kind { New, Reply, Forward, Draft }

    sealed interface Phase {
        data object Opening : Phase
        data object Ready : Phase
        data class Failed(val reason: String) : Phase

        /** An earlier attempt to send this draft may have worked. */
        data object Unsure : Phase
    }

    /** What can be typed in. */
    enum class Field {
        To, Cc, Bcc, Subject, Body, Ask;

        companion object {
            val people = listOf(To, Cc, Bcc)
        }
    }

    /** What became of the mail that is answered or forwarded. */
    sealed interface OriginalState {
        data object Settled : OriginalState
        data object Loading : OriginalState
        data class Failed(val reason: String) : OriginalState
    }

    /** Something the message says: once it changes, the message is not kept any more. */
    private inner class Part<T>(first: T) : ReadWriteProperty<Any?, T> {
        private val state = mutableStateOf(first)
        override fun getValue(thisRef: Any?, property: KProperty<*>) = state.value
        override fun setValue(thisRef: Any?, property: KProperty<*>, value: T) {
            if (value == state.value) return
            state.value = value
            touch()
        }
    }

    val editor = Editor()
    val keyboard = Keyboard(this)
    val drafting = Drafting(this)
    val lookup = RecipientLookup(this)

    var composition: Composition? = null

    /** The draft keeps this id from its first save until it is sent. */
    var id = "draft:${UUID.randomUUID()}"
    var kind by mutableStateOf(Kind.New)
    var phase by mutableStateOf<Phase>(Phase.Opening)

    // Fields

    var accountId by Part("")
    private var people by Part(Field.people.associateWith { emptyList<Recipient>() })

    /** What is typed. Of an address, what is not one yet. */
    private val inputs = (Field.entries - Field.Body).associateWith { TextFieldState() }
    var files by Part(emptyList<ComposeFile>())

    /** Counts the choices of files that are still being looked at: what they bring is not among the [files] yet. */
    var arriving by mutableIntStateOf(0)

    /** The signature of the mailbox stands under the text. */
    var isSigned by Part(false)

    /** Copies and the sender are unfolded. */
    var showsAllFields by mutableStateOf(false)

    /** The message's HTML around the text: what stood there when it was opened. */
    var body = ComposeBody()
    var original by Part<KeptOriginal?>(null)
    var originalState by mutableStateOf<OriginalState>(OriginalState.Settled)
    var answered: MessageDetail? = null

    // Belonging to a conversation

    var threadId: String? = null
    var inReplyTo: String? = null
    var references: String? = null

    /** The answer goes to somebody else than the sender, or may. */
    var notice by mutableStateOf<ReplyFields.Notice?>(null)

    /** Sending it did not work before. */
    var failure by mutableStateOf<ComposeFailure?>(null)

    // Being kept

    /** The latest changes are kept. */
    var isSaved by mutableStateOf(false)
    var saveProblem by mutableStateOf<String?>(null)

    /** Counts the changes. */
    var changes = 0
        private set

    /** The message as it was opened. */
    var opened: ComposeRequest? = null

    /** There is a draft with the message's id, and this is in it. */
    var hasDraft = false
    var kept: ComposeRequest? = null

    /** It was kept in a pause while typing: the mail server gets it later, or when its page closes. */
    var isHeldBack = false

    /** It came with a text that is nowhere else, such as an answer the AI wrote. */
    var cameWithText = false

    /** A draft on the server that this message takes the place of. */
    var replacedDraft: String? = null

    /** It was thrown away. A file that arrives afterwards must not bring it back. */
    var isDiscarded = false
    var pause: Job? = null

    /**
     * Saving, sending and discarding happen one after the other, in the order they were asked for: an earlier
     * save must never come after a later one.
     */
    val lane = Mutex()

    // Being sent

    var openedCheck = SendCheck.Opened()

    /** The conversation that went to the archive with the answer. */
    var archived: ThreadSummary? = null

    /** How far it is on its way out: it is looked through first, and then put into the outbox. */
    enum class Stage { Writing, Checking, Queueing, Sent }

    var stage by mutableStateOf(Stage.Writing)

    /** It is no draft any more, unless it is taken back. */
    val isLeaving get() = stage >= Stage.Queueing

    /** Goes up when somebody to write to is missing. */
    var shakes by mutableIntStateOf(0)

    // Its page

    /** The writer is telling the AI what to write. */
    var isAsking by mutableStateOf(false)

    /** What becomes of the message when its page closes. */
    enum class Ending {
        /** It waits at the bottom of the lists. */
        Waiting,
        Drafts, Discarded,
    }

    var ending = Ending.Waiting
    val dockId = UUID.randomUUID().toString()

    /** Typing goes on here. */
    var focus by mutableStateOf<Field?>(null)
        private set

    /** Where the keyboard was the last time. */
    var lastFocus: Field? = null
        private set

    /** Where it comes back to once what opened over the page is closed. */
    var goesOnAt: Field? = null
    private val requesters = inputs.mapValues { FocusRequester() }

    init {
        editor.onChange = ::touch
        editor.onFocus = { if (it) didFocus(Field.Body) else didBlur(Field.Body) }
        editor.readOriginal = { original }
        editor.restoreOriginal = { original = it }
        editor.onPictures = ::attachPictures
        editor.onLinkRequest = ::askForLink
    }

    // People

    operator fun get(field: Field): List<Recipient> = people[field].orEmpty()

    operator fun set(field: Field, new: List<Recipient>) {
        people = people + (field to new)
    }

    val everyone: List<Recipient> get() = Field.people.flatMap(::get)

    fun input(field: Field): TextFieldState = inputs.getValue(field)

    fun typed(field: Field): String = input(field).text.toString()

    fun type(text: String, field: Field) {
        if (text == typed(field)) return
        input(field).setTextAndPlaceCursorAtEnd(text)
        if (field != Field.Ask) touch()
    }

    var subject: String
        get() = typed(Field.Subject)
        set(value) = type(value, Field.Subject)

    /** Adds people who are not there yet. */
    fun add(new: List<Recipient>, field: Field) {
        if (new.isEmpty()) return
        this[field] = (this[field] + new).distinctBy { it.id }
        if (field != Field.To) showsAllFields = true
    }

    fun remove(person: Recipient, field: Field) {
        this[field] = this[field].filter { it.id != person.id }
    }

    /** Puts a better name or address in the place of a person. */
    fun replace(person: Recipient, other: Recipient) {
        for (field in Field.people) this[field] = this[field].map { if (it.id == person.id) other else it }.distinctBy { it.id }
    }

    /** Makes addresses of everything that is still being typed. */
    fun commitTyped() {
        for (field in Field.people) {
            val people = AddressRules.parse(typed(field))
            type("", field)
            add(people, field)
        }
    }

    // The sender

    val account: Account? get() = app.account(accountId)

    /** What the mailbox signs with, whether or not this message is signed. */
    val offeredSignature: String get() = body.signature ?: account?.signature?.let(HtmlText::trimmed).orEmpty()
    val signature: String get() = if (isSigned) offeredSignature else ""

    fun setAccount(id: String) {
        if (id == accountId) return
        // The signature belongs to the mailbox.
        body = body.copy(signature = null)
        accountId = id
    }

    // The whole message

    /** The message as it is now. What is half typed in a field goes along, so that it is kept. */
    val request: ComposeRequest
        get() {
            fun addresses(field: Field) = (this[field] + AddressRules.parse(typed(field))).map { it.email }
            val whole = body.copy(text = drafting.replaced ?: editor.text, signature = signature, original = original)
            return ComposeRequest(
                accountId = accountId, to = addresses(Field.To), cc = addresses(Field.Cc), bcc = addresses(Field.Bcc), subject = subject,
                htmlBody = whole.html, textBody = whole.plainText, inReplyTo = inReplyTo, references = references, threadId = threadId, draftId = id,
                attachments = files.mapNotNull { it.attachment },
            )
        }

    /** Nothing in it at all. */
    val isEmpty: Boolean
        get() = everyone.isEmpty() && (Field.people + Field.Subject).all { HtmlText.trimmed(typed(it)).isEmpty() } && editor.isBlank && files.isEmpty()

    /** Nobody would miss it: it is empty, or just as it was when it was opened. */
    val isUntouched: Boolean get() = isEmpty || !cameWithText && request == opened

    /** After every change: the message is not kept any more, and will be in a moment. */
    fun touch() {
        if (phase != Phase.Ready) return
        changes++
        isSaved = false
        saveSoon()
    }

    // Focus

    fun requester(field: Field): FocusRequester = requesters.getValue(field)

    /** Brings the keyboard there. */
    fun focus(field: Field) {
        if (field != Field.Body) return requester(field).requestFocus().let {}
        editor.host?.focus()
        keyboard.show()
    }

    fun didFocus(field: Field) {
        focus = field
        if (field == Field.Ask) return
        lastFocus = field
        isAsking = false
    }

    fun didBlur(field: Field) {
        if (focus == field) focus = null
    }
}

/** Why a message could not be sent, and when. */
data class ComposeFailure(
    val date: Long,
    /** What the server said, if anything. */
    val detail: String,
)

val Account.canSend: Boolean get() = serverConfig.receiveOnly != true
