package app.waftmail.ui

import android.content.res.Resources
import androidx.annotation.PluralsRes
import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import app.waftmail.R

// The words of the app. While a page is written they stand in the code in Chinese; `scripts/strings.py`
// puts them into the resources, with the translations of the iPhone app.

/** In a composable. */
@Composable @ReadOnlyComposable
fun str(@StringRes id: Int): String = stringResource(id)

@Composable @ReadOnlyComposable
fun str(@StringRes id: Int, vararg values: Any): String = stringResource(id, *values)

@Composable @ReadOnlyComposable
fun plural(@PluralsRes id: Int, count: Int, vararg values: Any): String = pluralStringResource(id, count, *values)

/** Everywhere else, in the language of the moment. */
fun text(@StringRes id: Int): String = Words.resources.getString(id)

fun text(@StringRes id: Int, vararg values: Any): String = Words.resources.getString(id, *values)

fun pluralText(@PluralsRes id: Int, count: Int, vararg values: Any): String = Words.resources.getQuantityString(id, count, *values)

object Words {
    /** Of the app, which follows the language. Given when the app starts. */
    lateinit var from: () -> Resources
    val resources: Resources get() = from()
}

/** One after the other, as names are listed in a sentence. */
val List<String>.listed: String get() = joinToString(text(R.string.text))
