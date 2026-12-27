package app.waftmail.features.settings

import android.icu.text.Transliterator
import app.waftmail.core.ContactSuggestion
import app.waftmail.stores.app
import java.nio.ByteBuffer
import java.nio.charset.Charset
import java.text.Collator
import java.text.Normalizer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.withContext

/** Everyone the mail code knows from the mail of all mailboxes, and those imported. */
class ContactBook(
    /** Those written with most, then the others by name. */
    val frequent: List<Person>, val others: List<Person>,
    /** All of them as a file for other apps. */
    val csv: String,
) {
    class Person(val name: String, val email: String, spell: (String) -> String) {
        /** What is typed is looked for in both, and in the name in Latin letters: a Chinese one is found by its sound. */
        private val words = fold("$name\n$email")
        private val sound = fold(spell(name)).replace(" ", "")
        val title get() = name.ifEmpty { email }

        fun fits(typed: String) = typed in words || typed.replace(" ", "") in sound
    }

    val count get() = frequent.size + others.size

    /** Those whose name, address or sound contains what was typed. */
    fun matching(typed: String): ContactBook {
        val words = fold(typed.trim())
        return if (words.isEmpty()) this else ContactBook(frequent.filter { it.fits(words) }, others.filter { it.fits(words) }, csv)
    }

    companion object {
        private val latin by lazy { Transliterator.getInstance("Han-Latin/Names; Any-Latin; Latin-ASCII") }

        suspend fun load(): ContactBook = withContext(Dispatchers.Default) {
            val suggested = async { app.core.contacts("") }
            of(app.core.exportContacts(), suggested.await(), latin::transliterate)
        }

        /** How many there are, without getting them ready for a search. */
        suspend fun count(): Int = withContext(Dispatchers.Default) { people(app.core.exportContacts()).size }

        /** [csv]: all of them. [suggested]: some, the most frequent first. [spell]: turns a name into Latin letters. */
        fun of(csv: String, suggested: List<ContactSuggestion>, spell: (String) -> String): ContactBook {
            val people = people(csv).map { (name, email) -> Person(name, email, spell) }
            val known = people.associateBy { it.email }
            // Those only imported so far have no mail to count.
            val frequent = suggested.filter { it.score > 0 }.mapNotNull { known[it.email] }.distinct()
            return ContactBook(frequent, (people - frequent.toSet()).sortedWith(compareBy(Collator.getInstance()) { it.title }), csv)
        }

        /** Without what does not matter when words are compared: capitals, accents and wide letters. */
        private fun fold(text: String) = Normalizer.normalize(text, Normalizer.Form.NFKD).replace(Marks, "").lowercase()
        private val Marks = Regex("\\p{Mn}")

        // The file

        /** The people of the file the mail code writes: a name and an address in each row. */
        private fun people(csv: String): List<Pair<String, String>> =
            rows(csv).drop(1).filter { it.size >= 2 && it[1].isNotEmpty() }.map { plain(it[0]) to plain(it[1]) }

        private fun rows(csv: String): List<List<String>> {
            val rows = mutableListOf<List<String>>()
            var row = mutableListOf<String>()
            val cell = StringBuilder()
            var isQuoted = false
            var last = ' '
            fun endCell() {
                row += cell.toString()
                cell.clear()
            }
            fun endRow() {
                endCell()
                rows += row
                row = mutableListOf()
            }
            for (letter in csv.removePrefix("\uFEFF")) {
                if (letter == '"') {
                    // Two of them inside a quoted cell stand for one.
                    if (!isQuoted && last == '"') cell.append(letter)
                    isQuoted = !isQuoted
                } else if (isQuoted) {
                    cell.append(letter)
                } else when (letter) {
                    ',' -> endCell()
                    '\n' -> endRow()
                    '\r' -> {}
                    else -> cell.append(letter)
                }
                last = letter
            }
            if (cell.isNotEmpty() || row.isNotEmpty()) endRow()
            return rows
        }

        /** A cell a spreadsheet would take for a formula has an apostrophe in front. */
        private fun plain(cell: String): String {
            val start = cell.trimStart('\'').trimStart(' ').firstOrNull() ?: return cell
            return if (cell.startsWith('\'') && start in "=+-@\t\r\n＝＋－＠") cell.drop(1) else cell
        }

        /** The text of a file from another app, whichever way it was written. */
        fun text(bytes: ByteArray): String? {
            fun read(charset: Charset) = runCatching { charset.newDecoder().decode(ByteBuffer.wrap(bytes)).toString() }.getOrNull()
            val start = bytes.take(2).map(Byte::toInt)
            if (start == listOf(-1, -2) || start == listOf(-2, -1)) return read(Charsets.UTF_16)
            // Older mail programs in China.
            return read(Charsets.UTF_8) ?: read(charset("GB18030"))
        }
    }
}
