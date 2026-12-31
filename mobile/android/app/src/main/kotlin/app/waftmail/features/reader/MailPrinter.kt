package app.waftmail.features.reader

import android.content.Context
import android.os.Bundle
import android.os.CancellationSignal
import android.os.ParcelFileDescriptor
import android.print.PageRange
import android.print.PrintAttributes
import android.print.PrintDocumentAdapter
import android.print.PrintManager
import android.view.View.MeasureSpec
import app.waftmail.R
import app.waftmail.core.CoreError
import app.waftmail.core.MessageDetail
import app.waftmail.core.Participant
import app.waftmail.mail.MailBody
import app.waftmail.mail.MailPage
import app.waftmail.mail.MailWebView
import app.waftmail.stores.app
import app.waftmail.ui.DateText
import app.waftmail.ui.orNoSubject
import app.waftmail.ui.text
import kotlin.math.roundToInt
import kotlinx.coroutines.delay

/** Prints a message, or keeps it as a PDF. On paper a mail is always light, with who wrote it, to whom and when above it. */
object MailPrinter {
    /** What the web view lays out a page for that goes on A4, between its margins. */
    private const val WIDTH = 690

    fun print(mail: MailBody) {
        app.attempt {
            val activity = app.activity ?: return@attempt
            mail.load()
            (mail.phase as? MailBody.Phase.Failed)?.let { throw CoreError(it.reason) }
            if (!MailWebView.isThere) throw CoreError(text(R.string.couldnt_print_this_message_try_again))
            // Drawn once more, out of sight and as it is for paper. The system asks it for its pages.
            val copy = mail.pageBeside()
            val web = MailWebView.next(activity)
            val unit = activity.resources.displayMetrics.density
            web.measure(MeasureSpec.makeMeasureSpec((WIDTH * unit).roundToInt(), MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec((900 * unit).roundToInt(), MeasureSpec.EXACTLY))
            web.layout(0, 0, web.measuredWidth, web.measuredHeight)
            web.show(MailPage(darkens = false, showsRemote = mail.showsPictures, opensQuotes = true, heading = heading(mail.message)), copy)
            for (attempt in 0 until 200) if (copy.isDrawn) break else delay(30)
            if (!copy.isDrawn) {
                web.close()
                throw CoreError(text(R.string.couldnt_print_this_message_try_again))
            }
            web.waitForPictures()
            val name = mail.message.subject.ifEmpty { text(R.string.word_message) }
            val pages = Pages(web.createPrintDocumentAdapter(name), web::close)
            (activity.getSystemService(Context.PRINT_SERVICE) as PrintManager).print(name, pages, PrintAttributes.Builder().build())
        }
    }

    private fun heading(message: MessageDetail): String {
        fun all(people: List<Participant>) = people.joinToString(text(R.string.text), transform = MailExport::person)
        val facts = buildList {
            add(text(R.string.from) to MailExport.person(message.from))
            if (message.to.isNotEmpty()) add(text(R.string.to_3) to all(message.to))
            if (message.cc.isNotEmpty()) add(text(R.string.cc) to all(message.cc))
            add(text(R.string.date_2) to DateText.exact(message.date))
        }
        return "<h1>${MailPage.escaped(message.subject.orNoSubject)}</h1>" +
            facts.joinToString("") { (name, value) -> "<div><b>${MailPage.escaped(name)}</b><span>${MailPage.escaped(value)}</span></div>" }
    }

    /** The pages the web view makes, and word of when nobody needs them any more. */
    private class Pages(private val web: PrintDocumentAdapter, private val done: () -> Unit) : PrintDocumentAdapter() {
        override fun onStart() = web.onStart()

        override fun onLayout(before: PrintAttributes?, now: PrintAttributes, signal: CancellationSignal?, answer: LayoutResultCallback, extras: Bundle?) =
            web.onLayout(before, now, signal, answer, extras)

        override fun onWrite(pages: Array<out PageRange>, file: ParcelFileDescriptor, signal: CancellationSignal?, answer: WriteResultCallback) =
            web.onWrite(pages, file, signal, answer)

        override fun onFinish() {
            web.onFinish()
            done()
        }
    }
}
