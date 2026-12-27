package app.waftmail.ui

import app.waftmail.R
import app.waftmail.core.ThreadSummary
import app.waftmail.stores.MoveOption
import app.waftmail.stores.MoveTargets
import app.waftmail.stores.app

/**
 * The labels of its mailbox, and the categories where mail is sorted. A conversation is in one label at a
 * time: choosing another moves it there. [sorts]: mail of this kind has categories at all.
 */
fun MenuBuilder.filingMenu(thread: ThreadSummary, sorts: Boolean = true) {
    val one = listOf(thread)
    // Longer lists have a search field, behind 移动到….
    val labels = app.labels(thread.accountId).filter { !it.isSystem }.takeIf { it.size <= 30 }.orEmpty()
    val isSorted = sorts && (thread.triageCategory != null || thread.needsReply || app.triage.reply > 0 || app.triage.categories.isNotEmpty())
    if (labels.isEmpty() && !isSorted) return
    more(text(R.string.categories_and_labels), R.drawable.ic_label) {
        val options = MoveTargets.options(one, app.folders, app.accounts)
        for (label in labels) {
            item(label.name, dot = cssColor(label.color), isChecked = thread.folderId == label.id || label.remoteName in thread.labels) {
                val to = options.firstOrNull { (it.destination as? MoveOption.Destination.Folder)?.ids?.get(thread.accountId) == label.id }
                if (to != null) app.mail.move(one, to)
            }
        }
        if (!isSorted) return@more
        line()
        item(text(MailCategory.Reply.title), isChecked = thread.needsReply) { app.mail.setNeedsReply(one, !thread.needsReply) }
        line()
        for (category in MailCategory.all) {
            item(text(category.title), isChecked = thread.triageCategory == category.id) {
                if (thread.triageCategory != category.id) app.mail.setCategory(one, category)
            }
        }
    }
}
