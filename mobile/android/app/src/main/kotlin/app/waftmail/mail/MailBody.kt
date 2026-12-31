package app.waftmail.mail

import android.util.LruCache
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.waftmail.R
import app.waftmail.core.AttachmentInfo
import app.waftmail.core.CoreError
import app.waftmail.core.MessageBody
import app.waftmail.core.MessageDetail
import app.waftmail.stores.app
import app.waftmail.ui.text
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.double
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/**
 * The body of one message on screen: its text from the mail code, the page it is drawn on, and what the
 * reader has done with it.
 */
@Stable
class MailBody(message: MessageDetail) {
    sealed interface Phase {
        data object Loading : Phase
        data object Ready : Phase
        data class Failed(val reason: String) : Phase
    }

    var message by mutableStateOf(message)
        private set
    var phase by mutableStateOf<Phase>(Phase.Loading)
        private set
    var content by mutableStateOf(MailContent())
        private set

    /** Pictures from the network are in view: the settings allow them, or the reader asked. */
    var showsPictures by mutableStateOf(false)
        private set
    var wasAsked by mutableStateOf(false)
        private set

    /** The pictures of this sender are always shown. */
    var isTrusted by mutableStateOf(false)
        private set

    /** The reader wants a designed mail on its own white sheet, or not, whatever the settings say. */
    var isDarkened by mutableStateOf<Boolean?>(null)

    // What the page says about itself once it is drawn

    var isDrawn by mutableStateOf(false)
        private set
    var isSheet by mutableStateOf(false)
        private set

    /** In the page's own points, which are those of the display. */
    var height by mutableFloatStateOf(heights[key(message)] ?: 0f)
        private set

    /** Counts the pages drawn: a new one has no translation and no marks of a search yet. */
    var pages by mutableIntStateOf(0)
        private set

    /** Counts the times translations were put in place, or taken out: they move what is below them. */
    var changes by mutableIntStateOf(0)
        private set

    /** How many pixels further down the part begins that its view shows, in a mail too long for any view. */
    var part = 0
        private set

    fun showPart(start: Int) {
        if (part == start) return
        part = start
        web?.scrollTo(0, start)
        web?.invalidate()
    }

    /** Where the reader is, unless that is at the very top. */
    var place: MailPlace? = null

    /** The parts of quoted history the reader opened, by their numbers. */
    var openQuotes: List<Int> = emptyList()

    /** One of two pages beside each other, the mail as it was written and its translation. */
    var isBeside = false
        private set

    /** The paragraphs in another language, as text with numbered marks. */
    private var foreign: List<String> = emptyList()
    private var inlinePictures: Deferred<Map<String, String>>? = null
    @Volatile private var blocksTrackers = true

    /** What the mail is drawn in. While pages change places there may be two for a moment: the newer one counts. */
    private val stages = ArrayList<MailWebView>(1)
    val web: MailWebView? get() = stages.lastOrNull()

    /** Another page of the same mail, which shows as much of it, to stand beside one like it. */
    fun pageBeside() = MailBody(message).also {
        it.phase = phase
        it.content = content
        it.showsPictures = showsPictures
        it.blocksTrackers = blocksTrackers
        it.isDarkened = isDarkened
        it.openQuotes = openQuotes
        it.isBeside = true
        it.height = 0f
    }

    // Loading

    suspend fun load() {
        if (phase == Phase.Ready) return
        phase = Phase.Loading
        try {
            blocksTrackers = app.settings.blockTrackers
            val key = key(message) + if (blocksTrackers) "" else "+trackers"
            content = known[key] ?: prepared(blocksTrackers).also { known.put(key, it) }
            if (content.remotePictures > 0) showsPictures = mayShowPictures()
            phase = Phase.Ready
        } catch (error: CancellationException) {
            throw error
        } catch (error: Exception) {
            phase = Phase.Failed(error.message ?: error.toString())
        }
    }

    private suspend fun prepared(blocksTrackers: Boolean): MailContent {
        val body = loadedBody()
        if (PlainMail.isPlain(body.htmlBody)) return MailContent.plain(body.textBody)
        return MailContent.of(app.core.prepareHtml(body.htmlBody, showRemoteImages = true, blocksTrackers), body.textBody, body.inlinePreviews)
    }

    private suspend fun loadedBody(): MessageBody {
        if (message.htmlBody.isNotEmpty() || message.textBody.isNotEmpty()) return MessageBody(message.htmlBody, message.textBody, emptyMap())
        message.bodyVersion?.let { version -> app.core.body(message.id, version)?.let { return it } }
        // The body was replaced since the conversation was read, as when a draft was edited elsewhere.
        val current = app.core.thread(message.threadId, message.isSpam)?.messages?.firstOrNull { it.id == message.id }
        current?.bodyVersion?.let { version ->
            message = current
            app.core.body(current.id, version)?.let { return it }
        }
        throw CoreError(text(R.string.the_message_has_changed_refresh_and))
    }

    // Pictures

    /**
     * Pictures from the network tell their sender that the mail was read. They load by themselves only
     * when the settings say so and nothing is wrong with the mail, or when the reader trusts this sender.
     */
    private suspend fun mayShowPictures(): Boolean {
        if (message.isSpam) return false
        if (app.settings.blockRemoteImages) {
            isTrusted = runCatching { app.core.allowedImageSenders() }.getOrDefault(emptyList()).any { it.equals(message.from.email, ignoreCase = true) }
            if (!isTrusted) return false
        }
        val verdict = message.securityAnalysis ?: runCatching { app.core.analyzeSecurity(message.id) }.getOrNull()
        return verdict?.riskLevel == "safe" || verdict?.riskLevel == "caution"
    }

    /**
     * Whether a picture from the network may come. The trackers among those in the mail are gone already, but
     * its styles may ask for others.
     */
    suspend fun mayLoad(address: String): Boolean =
        showsPictures && !(blocksTrackers && runCatching { app.core.isTracker(address) }.getOrDefault(false))

    fun showPictures() {
        if (showsPictures) return
        wasAsked = true
        showsPictures = true
    }

    /** The reader decided to see this sender's pictures from now on. */
    fun trust() {
        isTrusted = true
        wasAsked = false
    }

    /** Whether an attached picture stands in the text, rather than below it. */
    fun embeds(attachment: AttachmentInfo): Boolean = attachment.contentId?.let { MailContent.pictureName(it) in content.pictures } == true

    /** A picture attached to the mail, by the name its text calls it. Any thread may ask. */
    suspend fun attachedPicture(called: String): ByteArray? {
        val name = MailContent.pictureName(called)
        val attachment = message.attachments.firstOrNull { it.contentId?.let(MailContent::pictureName) == name } ?: return null
        val preview = content.previews[attachment.id] ?: attachment.previewDataUrl
        if (preview != null) return MailContent.bytes(preview)
        val pictures = synchronized(this) { inlinePictures ?: app.scope.async { loadInlinePictures() }.also { inlinePictures = it } }
        return MailContent.bytes(pictures.await()[attachment.id])
    }

    private suspend fun loadInlinePictures(): Map<String, String> {
        val version = message.bodyVersion ?: return emptyMap()
        val missing = message.attachments.filter { embeds(it) && it.id !in content.previews && it.previewDataUrl == null }.map { it.id }
        val found = HashMap<String, String>()
        for (ids in missing.chunked(8)) {
            val loaded = runCatching { app.core.inlineImages(message.id, version, ids) }.getOrNull() ?: continue
            for (attachment in loaded) attachment.previewDataUrl?.let { found[attachment.id] = it }
        }
        return found
    }

    // The page

    fun isShown(web: MailWebView) {
        if (web !in stages) stages += web
    }

    fun isGone(web: MailWebView) {
        val counted = this.web === web
        stages -= web
        // An older one that stays after all has missed what was done since, such as a translation.
        if (counted) this.web?.drawAnew()
        if (stages.isEmpty()) isDrawn = false
    }

    fun pageIsReady(height: Float, isSheet: Boolean) {
        this.isSheet = isSheet
        pages += 1
        resize(height)
        isDrawn = true
    }

    fun resize(height: Float) {
        if (this.height == height) return
        this.height = height
        if (!isBeside) heights[key(message)] = height
    }

    /** The paragraphs that are not in the target language, as text with numbered marks. */
    suspend fun paragraphs(target: String): List<String> {
        // The page may still be on its way when the reader already wants it translated.
        for (attempt in 0 until 200) {
            if (web?.isReady == true) break
            delay(30)
        }
        foreign = web?.run("waft.paragraphs(${JsonPrimitive(target)})")?.let { found -> (found as? JsonArray)?.map { it.jsonPrimitive.content } }.orEmpty()
        changes += 1
        return foreign
    }

    /**
     * Puts translations in place, by the paragraphs they are for: those without one stay as they were
     * (`null`), and the others go on waiting for theirs.
     */
    suspend fun place(translations: Map<String, String?>) {
        val texts = JsonArray(foreign.map { if (it in translations) JsonPrimitive(translations[it].orEmpty()) else JsonNull })
        web?.run("waft.translated($texts)")
        changes += 1
    }

    suspend fun showOriginal() {
        web?.run("waft.original()")
        changes += 1
    }

    /** How far down its paragraphs stand by themselves. */
    suspend fun tops(): List<Double> = numbers("waft.tops()")

    /**
     * Moves them down to where those of the page beside this one are, as far as they are behind. Returns
     * the same as [tops].
     */
    suspend fun level(tops: List<Double>): List<Double> = numbers("waft.level(${JsonArray(tops.map(::JsonPrimitive))})")

    private suspend fun numbers(script: String): List<Double> = (web?.run(script) as? JsonArray)?.map { it.jsonPrimitive.double }.orEmpty()

    /** Marks every place with these words, and returns how many there are. */
    suspend fun find(words: String): Int = runCatching { web?.run("waft.find(${JsonPrimitive(words)})")?.jsonPrimitive?.int }.getOrNull() ?: 0

    /** Marks one of them as the current one and returns where it stands, from the top and how high; without a number, none. */
    suspend fun goTo(number: Int?): Pair<Float, Float>? {
        val place = web?.run("waft.goTo(${number ?: -1})")
        if (number == null || place == null || place is JsonNull) return null
        val box = place.jsonObject
        return (box["top"] ?: return null).jsonPrimitive.double.toFloat() to (box["height"] ?: return null).jsonPrimitive.double.toFloat()
    }

    /** What stands at a height of the mail. */
    suspend fun placeAt(y: Float): MailPlace? {
        val place = numbers("waft.placeAt($y)")
        return if (place.size == 2) MailPlace.Text(place[0].toInt(), place[1]) else null
    }

    /** At which height a place of the mail is now. */
    suspend fun topOf(place: MailPlace): Float? = when (place) {
        is MailPlace.Above -> -place.distance
        is MailPlace.Below -> height + place.distance
        is MailPlace.Text -> (web?.run("waft.topOf(${place.block}, ${place.share})") as? JsonPrimitive)?.takeIf { it !is JsonNull }?.double?.toFloat()
    }

    companion object {
        /** Bodies stay at hand for a while, so that going back to a mail shows it at once. */
        private val known = object : LruCache<String, MailContent>(8 shl 20) {
            override fun sizeOf(key: String, value: MailContent) = value.html.length + value.text.length + value.previews.values.sumOf { it.length } + 256
        }

        /** How tall each was drawn, so that what stands below does not jump the next time. */
        private val heights = HashMap<String, Float>()

        private fun key(message: MessageDetail) = "${message.id}/${message.bodyVersion ?: 0}"

        /** For when memory runs short. */
        fun forget() = known.evictAll()
    }
}
