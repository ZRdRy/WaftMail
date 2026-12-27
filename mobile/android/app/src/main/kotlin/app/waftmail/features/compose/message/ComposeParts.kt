package app.waftmail.features.compose.message

import app.waftmail.R
import app.waftmail.features.compose.editor.EditorHistory.Change
import app.waftmail.features.compose.text.HtmlText
import app.waftmail.features.compose.text.RichLine
import app.waftmail.features.compose.text.RichText
import app.waftmail.features.compose.text.end
import app.waftmail.features.compose.text.plainText
import app.waftmail.stores.Prefs
import app.waftmail.stores.app
import app.waftmail.ui.Words
import app.waftmail.ui.pluralText
import app.waftmail.ui.text
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle

// Ready-made parts of a message: templates, the date, the signature, and the original.

/** As many templates as the settings have room for. */
private const val MOST_TEMPLATES = 30

fun ComposeModel.saveAsTemplate() {
    val words = HtmlText.trimmed(editor.text.plainText)
    if (words.isEmpty()) return
    val templates = app.prefs.templates
    if (templates.size >= MOST_TEMPLATES) return app.toasts.show(pluralText(R.plurals.you_already_have_templates_delete_some, MOST_TEMPLATES, MOST_TEMPLATES), R.drawable.ic_error)
    val name = HtmlText.trimmed(subject).ifEmpty { text(R.string.my_template, templates.size + 1) }
    app.prefs.templates = templates + Prefs.Template(name = name.take(24), text = words)
    app.toasts.show(text(R.string.saved_as_template))
}

/** Fills an empty message, or goes in at the caret: a few words into the line, more than one line between the lines. */
fun ComposeModel.insert(template: Prefs.Template) {
    val words = RichText.plain(template.text)
    if (editor.isBlank) editor.replace(words, words.end) else editor.insert(words, asLines = words.lines.size > 1)
    keyboard.closePanel()
}

fun ComposeModel.insertDate() {
    val format = DateTimeFormatter.ofLocalizedDate(FormatStyle.LONG).withLocale(Words.resources.configuration.locales[0])
    editor.insert(RichText.plain(LocalDate.now().format(format)))
    keyboard.closePanel()
}

/** The original goes on as text, a line apart from what is written, with an empty line below it. */
fun ComposeModel.moveOriginalIntoText() {
    val quote = original ?: return
    editor.history.willChange(Change.Command, 0)
    val lines = editor.text.lines.ifEmpty { listOf(RichLine()) }
    original = null
    editor.put(RichText(lines + RichLine() + quote.asText.lines + RichLine()), editor.start)
}

fun ComposeModel.removeOriginal() {
    val removed = original ?: return
    editor.history.willChange(Change.Command, 0)
    original = null
    app.toasts.show(text(R.string.quote_removed), R.drawable.ic_format_quote) { original = removed }
}

/** Opens the row where the writer says what the AI should write. */
fun ComposeModel.ask() {
    isAsking = true
}
