package app.waftmail.features.compose.message

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.waftmail.core.CoreError
import app.waftmail.features.compose.message.ComposeModel.Field
import app.waftmail.features.compose.rules.AddressRules
import app.waftmail.features.compose.rules.Recipient
import app.waftmail.features.compose.text.HtmlText
import app.waftmail.stores.app
import app.waftmail.ui.Haptic
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Finds people while an address is typed, and makes addresses of what was typed. */
@Stable
class RecipientLookup(private val model: ComposeModel) {
    data class Suggestion(
        val person: Recipient,
        /** Only the end of the address was found. */
        val isCompletion: Boolean = false,
    )

    /** The field that is typed in, and what fits. */
    var field by mutableStateOf<Field?>(null)
        private set
    var suggestions by mutableStateOf(emptyList<Suggestion>())
        private set

    /** Everybody who fits, more than are shown. */
    private var found = emptyList<Recipient>()

    /** The people written to most. */
    var favourites by mutableStateOf(emptyList<Recipient>())
        private set
    private var search: Job? = null

    private suspend fun contacts(query: String): List<Recipient> = try {
        app.core.contacts(query).map { Recipient(it.email, it.name) }
    } catch (_: CoreError) {
        emptyList()
    }

    suspend fun loadFavourites() {
        val own = app.accounts.mapTo(HashSet()) { it.email.lowercase() }
        favourites = contacts("").filter { it.id !in own }.take(8)
    }

    // Typing

    /** [isChoosing]: the last letters are not final yet, as in Chinese. */
    fun didType(words: String, field: Field, isChoosing: Boolean) {
        this.field = field
        if (!isChoosing && words.isNotEmpty() && isEnd(words)) return commit(field)
        search?.cancel()
        val query = HtmlText.trimmed(words)
        if (query.isEmpty()) return clear()
        search = app.scope.launch {
            delay(80)
            var fitting = find(query, field)
            // The keyboard sets syllables apart that belong together: "su li", "su'li".
            if (fitting.isEmpty() && isChoosing) query.filter(Char::isLetter).let { if (it != query) fitting = find(it, field) }
            suggestions = fitting
        }
    }

    /** A comma ends an address. So does a space, except in a name that is still being typed. */
    private fun isEnd(words: String): Boolean {
        val last = words.last()
        if (last in ",;，；、\n") return true
        if (!last.isWhitespace()) return false
        val word = HtmlText.trimmed(words)
        return '@' in word || AddressRules.known(Recipient(word), found) != null
    }

    private suspend fun find(query: String, field: Field): List<Suggestion> {
        val used = model[field].mapTo(HashSet()) { it.id }
        found = contacts(query).filter { it.id !in used }
        if (found.isNotEmpty()) return found.take(5).map { Suggestion(it) }
        val (_, domain) = AddressRules.typedDomain(query) ?: return emptyList()
        val known = (model.everyone.map { it.email } + app.accounts.map { it.email } + contacts("@$domain").map { it.email }).mapNotNull(AddressRules::domain)
        return AddressRules.completions(query, known + COMMON, 4).map { Suggestion(Recipient(it), isCompletion = true) }
    }

    // Taking over

    fun pick(suggestion: Suggestion) {
        val field = field ?: return
        Haptic.tick()
        model.type("", field)
        model.add(listOf(suggestion.person), field)
        clear()
    }

    /** Return takes the first suggestion, but not in the place of a whole address. In an empty field it goes on. */
    fun didReturn(field: Field) {
        val typed = HtmlText.trimmed(model.typed(field))
        if (typed.isEmpty()) return model.focus(Field.Subject)
        val first = suggestions.firstOrNull()
        if (first == null || AddressRules.isWhole(typed)) commit(field) else pick(first)
    }

    /** Puts somebody back into the field, to be put right. What was being typed there is taken over first. */
    fun correct(person: Recipient, field: Field) {
        commit(field)
        model.remove(person, field)
        model.type(person.email, field)
        model.focus(field)
    }

    /** Makes people of a text with addresses in it. `false`: there are none, it is only words. */
    fun paste(words: String, field: Field): Boolean {
        val people = AddressRules.parse(words)
        if (people.none { it.isSendable }) return false
        take(people, field)
        return true
    }

    fun didLeave(field: Field) {
        commit(field)
        if (this.field == field) this.field = null
    }

    private fun commit(field: Field) {
        val people = AddressRules.parse(model.typed(field))
        model.type("", field)
        if (people.isNotEmpty()) take(people, field)
        clear()
    }

    /** Adds people under the names they are known by. */
    private fun take(people: List<Recipient>, field: Field) {
        val named = people.map { AddressRules.known(it, found) ?: it }
        model.add(named, field)
        for (person in named) if (person.name.isEmpty()) app.scope.launch {
            AddressRules.known(person, contacts(person.email))?.let { if (it.name.isNotEmpty()) model.replace(person, it) }
        }
    }

    private fun clear() {
        search?.cancel()
        found = emptyList()
        suggestions = emptyList()
    }

    private companion object {
        val COMMON = listOf("gmail.com", "outlook.com", "qq.com", "163.com", "icloud.com", "126.com", "foxmail.com", "hotmail.com")
    }
}
