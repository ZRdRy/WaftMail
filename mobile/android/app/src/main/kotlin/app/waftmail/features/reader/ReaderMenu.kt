package app.waftmail.features.reader

import app.waftmail.R
import app.waftmail.core.MessageDetail
import app.waftmail.core.ThreadSummary
import app.waftmail.mail.Languages
import app.waftmail.mail.MailBody
import app.waftmail.mail.MailTranslation
import app.waftmail.mail.Sentence
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.stores.continueWriting
import app.waftmail.stores.editAgain
import app.waftmail.stores.forward
import app.waftmail.stores.reply
import app.waftmail.ui.Haptic
import app.waftmail.ui.MenuBuilder
import app.waftmail.ui.filingMenu
import app.waftmail.ui.text

/** Everything that can be done with a conversation, behind the "more" button. What is about one message is about the latest. */
fun MenuBuilder.readerMenu(reader: Reader, thread: ThreadSummary, latest: MessageDetail, isDark: Boolean) {
    val conversation = reader.conversation
    val mail = conversation.body(latest)
    val all = listOf(thread)
    side {
        if (!latest.isDraft) {
            item(text(R.string.reply_all), R.drawable.ic_reply_all) { app.reply(latest, all = true) }
            item(text(R.string.forward), R.drawable.ic_forward) { app.forward(latest) }
        }
        item(text(R.string.unread_2), R.drawable.ic_mark_email_unread) { reader.leave { app.mail.setRead(all, false) } }
    }
    line()
    translate(conversation.translation(latest), mail, latest)
    val isKnown = conversation.todos.isNotEmpty()
    item(if (isKnown) text(R.string.extract_to_dos_again) else text(R.string.extract_to_dos), R.drawable.ic_checklist) { extractTodos(latest, isKnown) }
    line()
    if (!thread.isSpam && !thread.isTrash) filingMenu(thread)
    item(text(R.string.move_to), R.drawable.ic_folder) { app.router.present(SheetRoute.Move(all)) }
    if (thread.isSpam) {
        item(text(R.string.not_spam), R.drawable.ic_inbox) { reader.leave { app.mail.notSpam(all) } }
    } else {
        item(text(R.string.move_to_spam), R.drawable.ic_gpp_maybe) { reader.leave { app.mail.spam(all) } }
    }
    line()
    item(text(R.string.find_in_message), R.drawable.ic_search) { reader.isFinding = true }
    textSize()
    more(text(R.string.export_and_print), R.drawable.ic_print) { exportItems(latest, mail, reader) }
    // Designed mail can keep its white sheet in the dark, or be darkened, one mail at a time.
    if (mail.isSheet && isDark) {
        val isDarkened = mail.isDarkened ?: app.settings.darkenMessages
        item(if (isDarkened) text(R.string.keep_original_colors) else text(R.string.dim_this_message), R.drawable.ic_contrast) { mail.isDarkened = !isDarkened }
    }
    val list = reader.list ?: return
    line()
    item(text(R.string.unsubscribe), R.drawable.ic_notifications_off, isDestructive = true) { list.leave(thread, reader) }
}

private fun MenuBuilder.translate(translation: MailTranslation, mail: MailBody, latest: MessageDetail) {
    when {
        translation.language == null -> {
            val isEnglish = Languages.isSame(translation.target, "en")
            item(if (isEnglish) text(R.string.translate) else text(R.string.translate_to_english), R.drawable.ic_translate, isEnabled = mail.content.text.isNotEmpty()) {
                Sentence(mail.content.text, latest.id, if (isEnglish) null else "en").present()
            }
        }
        translation.state == MailTranslation.State.Original ->
            item(text(R.string.translate_to, Languages.name(translation.target).orEmpty()), R.drawable.ic_translate) { translation.translate() }
        else -> item(text(R.string.show_original), R.drawable.ic_translate) { translation.showOriginal() }
    }
}

private val TextSizes = listOf(0.9, 1.0, 1.1, 1.25)

/** The size of the text in mail, the same setting as in the settings. */
private fun MenuBuilder.textSize() = more(text(R.string.text_size), R.drawable.ic_format_size) {
    val zoom = app.settings.textZoom
    fun size(title: String, icon: Int, to: Double?) = item(title, icon, isEnabled = to != null, staysOpen = true) {
        Haptic.tick()
        app.updateSettings { it.copy(textZoom = to ?: zoom) }
    }
    side {
        size(text(R.string.smaller), R.drawable.ic_text_decrease, TextSizes.lastOrNull { it < zoom - 0.01 })
        size(text(R.string.larger), R.drawable.ic_text_increase, TextSizes.firstOrNull { it > zoom + 0.01 })
    }
}

/** Ways to keep a message outside Waft, or to look at how it was sent. */
private fun MenuBuilder.exportItems(message: MessageDetail, mail: MailBody, reader: Reader) {
    item(text(R.string.print_or_save_as_pdf), R.drawable.ic_print) { MailPrinter.print(mail) }
    item(text(R.string.download_eml), R.drawable.ic_download) { MailExport.saveOriginal(message) }
    item(text(R.string.export_text), R.drawable.ic_description) { MailExport.saveText(mail) }
    item(text(R.string.copy_message_info), R.drawable.ic_content_copy) { MailExport.copyFacts(message) }
    item(text(R.string.view_original_message), R.drawable.ic_code) { reader.showSource(message) }
}

/** The entries for one message of a conversation, on a long press. */
fun MenuBuilder.messageMenu(message: MessageDetail, reader: Reader) {
    if (message.isDraft) return item(text(R.string.continue_writing), R.drawable.ic_edit_square) { app.continueWriting(message.id) }
    item(text(R.string.reply), R.drawable.ic_reply) { app.reply(message) }
    item(text(R.string.reply_all), R.drawable.ic_reply_all) { app.reply(message, all = true) }
    item(text(R.string.forward), R.drawable.ic_forward) { app.forward(message) }
    if (message.isSent) item(text(R.string.edit_as_new), R.drawable.ic_edit_square) { app.editAgain(message) }
    line()
    more(text(R.string.export_and_print), R.drawable.ic_print) { exportItems(message, reader.conversation.body(message), reader) }
    if (!message.isSent && !message.isSpam) {
        item(text(R.string.move_to_spam), R.drawable.ic_gpp_maybe) { reader.perform { app.mail.spam(message) } }
    }
}
