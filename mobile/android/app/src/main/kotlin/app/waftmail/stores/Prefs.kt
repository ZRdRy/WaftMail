package app.waftmail.stores

import android.content.SharedPreferences
import androidx.compose.runtime.mutableStateOf
import androidx.core.content.edit
import app.waftmail.core.CoreJson
import java.util.UUID
import kotlin.properties.ReadWriteProperty
import kotlin.reflect.KProperty
import kotlinx.serialization.Serializable

/** What a swipe on a row can do. */
enum class SwipeAction(val id: String) { Archive("archive"), Trash("trash"), Read("read"), Snooze("snooze"), Star("star"), Move("move") }

/** Choices that belong to this phone. What the desktop app has too is in [AppModel.settings], with the mail. */
class Prefs(val store: SharedPreferences) {
    enum class AfterDone { List, Next }

    /** [Important]: people and login codes. */
    enum class NotifyScope { All, Important, None }

    /** A reply to use again: its paragraphs, one per line. */
    data class Template(val id: String = UUID.randomUUID().toString(), val name: String, val text: String)

    /** Lines of the message shown under the subject, 0 to 2. */
    var previewLines by int("previewLines", 1)

    /** Swiping a row to the left: all the way, and the button beside it. */
    var swipeLeftFull by choice("swipeLeftFull", SwipeAction.Trash)
    var swipeLeftSecond by choice("swipeLeftSecond", SwipeAction.Archive)

    /** Swiping it to the right. */
    var swipeRightFull by choice("swipeRightFull", SwipeAction.Read)
    var swipeRightSecond by choice("swipeRightSecond", SwipeAction.Snooze)

    /** Where the reader goes once its message is archived, deleted or moved. */
    var afterDone by choice("afterDone", AfterDone.List)

    /** The unread count on the app's icon. */
    var badge by boolean("badge", true)

    /** Mailboxes that notify about less than everything. */
    var notifyScopes: Map<String, NotifyScope> by json("notifyScopes", emptyMap())

    /** The app has asked by itself whether it may notify. It does so once. */
    var askedToNotify by boolean("askedToNotify", false)

    /** The user declined that twice, after which the system does not let an app ask again. */
    var declinedToNotify by boolean("declinedToNotify", false)

    /** Asks for the fingerprint or the face when the app opens. */
    var lock by boolean("lock", false)

    /** Minutes away from the app before it locks. */
    var autoLockMinutes by int("autoLockMinutes", 1)

    /** Mail that came back unsent, by the ids of the drafts: what its writer has heard about in the app, and in a notification. */
    var toldUnsent: Set<String> by json("toldUnsent", emptySet())
    var noticedUnsent: Set<String> by json("noticedUnsent", emptySet())

    /** The mailbox new messages go out from; `null` uses the one being read. */
    var defaultFrom by string("defaultFrom")
    var addsSignature by boolean("addsSignature", true)
    var recentSearches: List<String> by json("recentSearches", emptyList())
    var foldedMailboxes: Set<String> by json("foldedMailboxes", emptySet())

    /** How wide the lists are beside the letter, once the line between them was dragged; in dp. */
    var listWidth by int("listWidth", 0)

    /** Kept with the mail; [AppModel] loads and saves them. */
    var templates: List<Template>
        get() = keptTemplates.value
        set(value) {
            if (value == keptTemplates.value) return
            keptTemplates.value = value
            saveTemplates(value)
        }
    private val keptTemplates = mutableStateOf(emptyList<Template>())
    private var saveTemplates: (List<Template>) -> Unit = {}

    fun keepTemplates(loaded: List<Template>, save: (List<Template>) -> Unit) {
        keptTemplates.value = loaded
        saveTemplates = save
    }

    private class Kept<T>(first: T, private val save: (T) -> Unit) : ReadWriteProperty<Any?, T> {
        private val state = mutableStateOf(first)
        override fun getValue(thisRef: Any?, property: KProperty<*>) = state.value
        override fun setValue(thisRef: Any?, property: KProperty<*>, value: T) {
            if (value == state.value) return
            state.value = value
            save(value)
        }
    }

    private fun int(key: String, fallback: Int) = Kept(store.getInt(key, fallback)) { store.edit { putInt(key, it) } }
    private fun boolean(key: String, fallback: Boolean) = Kept(store.getBoolean(key, fallback)) { store.edit { putBoolean(key, it) } }
    private fun string(key: String) = Kept(store.getString(key, null)) { store.edit { putString(key, it) } }
    private inline fun <reified T : Enum<T>> choice(key: String, fallback: T) =
        Kept(enumValues<T>().firstOrNull { it.name == store.getString(key, null) } ?: fallback) { store.edit { putString(key, it.name) } }

    private inline fun <reified T> json(key: String, fallback: T) =
        Kept(store.getString(key, null)?.let { runCatching { CoreJson.decodeFromString<T>(it) }.getOrNull() } ?: fallback) {
            store.edit { putString(key, CoreJson.encodeToString(it)) }
        }
}

/** The desktop app's format of the templates: a list of id, name and HTML. */
object Templates {
    const val KEY = "composeTemplates.v1"

    @Serializable
    private data class Saved(val id: String, val name: String, val html: String)

    fun read(json: String): List<Prefs.Template> =
        runCatching { CoreJson.decodeFromString<List<Saved>>(json) }.getOrDefault(emptyList()).map { Prefs.Template(it.id, it.name, text(it.html)) }

    fun write(templates: List<Prefs.Template>): String = CoreJson.encodeToString(templates.map { Saved(it.id, it.name, html(it.text)) })

    private fun html(text: String) = text.split('\n').joinToString("") { line ->
        val escaped = line.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
        "<p>${escaped.ifEmpty { "<br>" }}</p>"
    }

    private fun text(html: String): String {
        val any = setOf(RegexOption.IGNORE_CASE)
        val lines = html
            .replace(Regex("""<p[^>]*>\s*<br\s*/?>\s*</p>""", any), "\n")
            .replace(Regex("""<br\s*/?>|</(p|div|li|h[1-6]|blockquote)>""", any), "\n")
            .replace(Regex("""<li[^>]*>""", any), "• ")
            .replace(Regex("""<[^>]+>"""), "")
        return listOf("&nbsp;" to " ", "&lt;" to "<", "&gt;" to ">", "&quot;" to "\"", "&#39;" to "'", "&amp;" to "&")
            .fold(lines) { text, (code, letter) -> text.replace(code, letter) }.trim('\n')
    }
}
