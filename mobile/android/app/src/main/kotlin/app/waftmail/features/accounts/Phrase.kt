package app.waftmail.features.accounts

import android.content.res.Resources
import androidx.annotation.PluralsRes
import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.ui.platform.LocalResources
import app.waftmail.ui.Words

/**
 * Words for the user, named by a rule and looked up where they are shown: a text of the app with its
 * values, which may be phrases themselves, or the words of somebody else.
 */
@Immutable
data class Phrase private constructor(private val id: Int, private val values: List<Any>, private val count: Int?) {
    constructor(@StringRes id: Int, vararg values: Any) : this(id, values.toList(), count = null)

    fun from(resources: Resources): String {
        if (id == 0) return values.single() as String
        val read = Array(values.size) { at -> values[at].let { (it as? Phrase)?.from(resources) ?: it } }
        return when {
            count != null -> resources.getQuantityString(id, count, *read)
            read.isEmpty() -> resources.getString(id)
            else -> resources.getString(id, *read)
        }
    }

    companion object {
        fun of(words: String) = Phrase(0, listOf(words), count = null)

        fun counted(@PluralsRes id: Int, count: Int) = Phrase(id, listOf(count), count = count)
    }
}

@Composable @ReadOnlyComposable
fun str(phrase: Phrase): String = phrase.from(LocalResources.current)

fun text(phrase: Phrase): String = phrase.from(Words.resources)
