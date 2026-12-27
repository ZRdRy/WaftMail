package app.waftmail.features.system

import android.app.Notification
import android.app.PendingIntent
import android.content.Intent
import android.graphics.Typeface
import android.os.Build
import android.text.SpannableStringBuilder
import android.text.style.StyleSpan
import androidx.compose.runtime.snapshotFlow
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.RemoteInput
import androidx.core.text.inSpans
import app.waftmail.R
import app.waftmail.core.CoreEvent
import app.waftmail.core.CoreText
import app.waftmail.core.Delivery
import app.waftmail.core.FolderRole
import app.waftmail.core.ThreadQuery
import app.waftmail.core.ThreadSummary
import app.waftmail.stores.Launch
import app.waftmail.stores.Prefs
import app.waftmail.stores.Route
import app.waftmail.stores.app
import app.waftmail.system.Clipboard
import app.waftmail.system.IconBadge
import app.waftmail.system.NotificationAccess
import app.waftmail.ui.avatarPicture
import app.waftmail.ui.displayName
import app.waftmail.ui.groupedCode
import app.waftmail.ui.text
import app.waftmail.ui.title
import java.util.UUID
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.mapLatest
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/**
 * The notifications of mail that came while the app was not on the screen: one for each conversation, and
 * those of a mailbox together. A login code has the looks of its own.
 */
object MailNotices {
    private enum class Channel(val importance: Int) {
        Mail(NotificationManagerCompat.IMPORTANCE_DEFAULT), Codes(NotificationManagerCompat.IMPORTANCE_HIGH), Unsent(NotificationManagerCompat.IMPORTANCE_HIGH),
        Returned(NotificationManagerCompat.IMPORTANCE_DEFAULT), Sending(NotificationManagerCompat.IMPORTANCE_LOW);

        val title get() = when (this) {
            Mail -> text(R.string.incoming_mail)
            Codes -> text(R.string.sign_in_codes)
            Unsent -> text(R.string.unsent_messages)
            Returned -> text(R.string.word_snoozed)
            Sending -> text(R.string.sending_mail)
        }
    }

    // The kinds of notification. The tag beside it is the conversation, or the mailbox.
    private const val LETTER = 1
    private const val MAILBOX = 2

    /** The one without details. Another replaces it. */
    private const val PLAIN = 3

    /** Mail that could not be sent. */
    private const val UNSENT = 4

    /** Mail that was put off until now, read or not. */
    private const val RETURNED = 5

    private val manager by lazy { NotificationManagerCompat.from(app.context) }

    /** One after the other, so that no letter is news twice. */
    private val line = Mutex()

    /** The conversations told about, with the date of their latest message: once is enough. */
    private val told = HashMap<String, Long>()

    /** Nothing to tidy up otherwise. Unknown at first, so assumed. */
    private var hasPosted = true

    fun listen() {
        if (Launch.isDemo) manager.cancelAll()
        app.onEvent { event ->
            // On the screen, the pages show both.
            if (Presence.isOnScreen) return@onEvent
            when (event) {
                is CoreEvent.MailArrived -> app.scope.launch { postArrivals(event.mail.thread) }
                is CoreEvent.Delivery -> app.scope.launch { postUnsent() }
                else -> {}
            }
        }
        app.scope.launch {
            withContext(Dispatchers.Default) { nameChannels() }
            snapshotFlow { Triple(app.isReady, app.mailRevision, app.prefs.badge) }.collect { if (app.isReady) tidy() }
        }
        app.scope.launch {
            snapshotFlow { (app.router.path.lastOrNull() as? Route.Letter)?.ref?.id }.collect { opened ->
                if (opened == null || !hasPosted) return@collect
                remove(setOf(opened))
                bundle()
            }
        }
        app.scope.launch { askForPermission() }
    }

    /** The system shows them in its settings, in the language of the app. */
    private fun nameChannels() = manager.createNotificationChannelsCompat(
        Channel.entries.map { NotificationChannelCompat.Builder(it.name, it.importance).setName(it.title).build() },
    )

    // Posting

    /** Everything in the inbox has been seen: what comes from now on is news. */
    suspend fun remember() = line.withLock { Arrivals(app.core).remember() }

    /** Tells about the mail that came since the user last looked, and about [certain] in any case. */
    suspend fun postArrivals(certain: String? = null) = line.withLock { tell(Arrivals(app.core).take(certain)) }

    suspend fun post(thread: ThreadSummary, hasSignInLink: Boolean = false) = line.withLock { tell(listOf(thread), hasSignInLink) }

    /** Those the user wants to hear about; the most important one makes the sound. */
    private suspend fun tell(threads: List<ThreadSummary>, hasSignInLink: Boolean = false) {
        val letters = threads.take(20).filter { told[it.id] != it.lastDate }.mapNotNull { thread ->
            val letter = runCatching { app.core.thread(thread.id) }.getOrNull()?.let(Letter::of)?.copy(hasSignInLink = hasSignInLink)
            letter?.takeIf(::isWanted)?.also { told[thread.id] = thread.lastDate }
        }
        val first = letters.firstOrNull { it.isSignIn } ?: letters.firstOrNull { it.isPersonal } ?: letters.firstOrNull() ?: return
        if (!app.settings.showNotificationDetails) return postPlain(letters.singleOrNull())
        for (letter in letters) {
            val rest = letter.message.date + Clipboard.CODE_LIFETIME - System.currentTimeMillis()
            if (letter.code != null && rest > 0) {
                postCode(letter.code, letter.message.from.displayName, letter.thread, letter.message.id, rest, isNews = true)
            } else {
                show(letter.thread.id, LETTER, notice(letter, isLoud = letter === first))
            }
        }
        bundle()
    }

    private fun isWanted(letter: Letter) = letter.isWanted(app.prefs.notifyScopes[letter.thread.accountId] ?: Prefs.NotifyScope.All, app.settings)

    /** Reminds of mail that was put off until now. */
    suspend fun postReturned(threads: List<ThreadSummary>) = line.withLock {
        val hidden = builder(Channel.Returned, opening(threads.singleOrNull()?.let { NoticeInfo(it.accountId, it.id) } ?: NoticeInfo())).setContentTitle(text(R.string.snoozed_mail_is_back))
        if (!app.settings.showNotificationDetails) return@withLock show(null, RETURNED, hidden.build())
        for ((at, thread) in threads.take(20).withIndex()) {
            val letter = runCatching { app.core.thread(thread.id) }.getOrNull()?.let { Letter.of(it, onlyUnread = false) } ?: continue
            told[thread.id] = thread.lastDate
            show(thread.id, RETURNED, notice(letter, isLoud = at == 0, isBack = true))
        }
    }

    private fun notice(letter: Letter, isLoud: Boolean, isBack: Boolean = false): Notification {
        val thread = letter.thread
        val from = letter.message.from
        val account = app.account(thread.accountId)
        val info = NoticeInfo(thread.accountId, thread.id, letter.message.id, from.email, letter.code)
        val subject = Letter.line(thread.title, 80)
        val snippet = Letter.line(letter.message.snippet, 160)
        val words = if (letter.code == null || letter.code in snippet) snippet else text(R.string.code, groupedCode(letter.code))
        val whole = SpannableStringBuilder().inSpans(StyleSpan(Typeface.BOLD)) { append(subject) }
        if (words.isNotEmpty()) whole.append('\n').append(words)
        return builder(if (isBack) Channel.Returned else Channel.Mail, opening(info))
            .setContentTitle(Letter.line(from.displayName, 40).ifEmpty { text(R.string.unknown_sender) })
            .setContentText(subject)
            .setStyle(NotificationCompat.BigTextStyle().bigText(whole))
            .setLargeIcon(avatarPicture(from.displayName, from.email, app.context))
            .setSubText(if (isBack) Channel.Returned.title else account?.takeIf { app.accounts.size > 1 }?.let(app::name))
            .setWhen(if (isBack) System.currentTimeMillis() else letter.message.date).setShowWhen(true)
            .setGroup(thread.accountId.takeUnless { isBack }).setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN)
            .setSilent(!isLoud)
            .apply {
                if (letter.code != null) addAction(button(NoticeAction.Copy, info))
                if (letter.canBeAnswered && account?.serverConfig?.receiveOnly != true) addAction(button(NoticeAction.Reply, info))
                addAction(button(NoticeAction.Archive, info))
                if (letter.message.isUnread) addAction(button(NoticeAction.Read, info))
            }
            .build()
    }

    /**
     * A login code that was seen in the app already and may be needed in the next one: it stays at hand,
     * without a word about it.
     */
    fun keep(arrival: SignInCodes.Arrival) {
        val letter = arrival.letter ?: return
        if (app.settings.showNotificationDetails) postCode(arrival.notch.payload, arrival.notch.sender, letter, arrival.notch.messageId, arrival.rest, isNews = false)
    }

    /** The code itself in large type, with the button to copy it. Newer phones keep it in view, in the status bar as well, for as long as it is good. */
    private fun postCode(code: String, sender: String, thread: ThreadSummary, message: String?, rest: Long, isNews: Boolean) {
        val info = NoticeInfo(thread.accountId, thread.id, message, code = code)
        val staysInView = Build.VERSION.SDK_INT >= 36
        val notice = builder(Channel.Codes, opening(info))
            .setContentTitle(groupedCode(code))
            .setContentText(text(R.string.sign_in_code, Letter.line(sender, 40)))
            .setSilent(!isNews)
            .addAction(button(NoticeAction.Copy, info))
            .addAction(button(NoticeAction.Archive, info))
            .setOngoing(staysInView).setRequestPromotedOngoing(staysInView)
            .setShortCriticalText(groupedCode(code).takeIf { it.length <= 7 } ?: code)
        // One that nobody saw stays where the system does not keep it in view.
        if (staysInView || !isNews) notice.setTimeoutAfter(rest.coerceAtMost(Clipboard.CODE_LIFETIME))
        show(thread.id, LETTER, notice.build())
    }

    private fun postPlain(letter: Letter?) {
        val info = letter?.let { NoticeInfo(it.thread.accountId, it.thread.id, it.message.id) } ?: NoticeInfo()
        show(null, PLAIN, builder(Channel.Mail, opening(info)).setContentTitle(text(R.string.new_mail)).build())
    }

    /**
     * Tells about mail that came back while nobody was looking. So did mail that was on its way when Android
     * ended the app: nobody knows whether it arrived.
     */
    suspend fun postUnsent(): Unit = line.withLock {
        val back = runCatching { app.core.deliveries() }.getOrNull()?.filter { !it.isLeaving } ?: return
        for (mail in back) if (mail.id !in app.prefs.toldUnsent && mail.id !in app.prefs.noticedUnsent) {
            val isCertain = mail.state == Delivery.State.Failed
            val why = mail.detail?.let(CoreText::localized) ?: text(R.string.waft_couldnt_tell_whether_the_last)
            val notice = builder(Channel.Unsent, opening(NoticeInfo(), Arriving.Place.Drafts))
                .setContentTitle(text(if (isCertain) R.string.a_message_wasnt_sent else R.string.a_message_may_not_have_been))
            show(mail.id, UNSENT, notice.setContentText(why).setStyle(NotificationCompat.BigTextStyle().bigText(why)).build())
        }
        app.prefs.noticedUnsent = back.mapTo(HashSet()) { it.id }
    }

    /** An answer written in a notification that could not even be put in line. Its text is not lost. */
    fun postLost(reply: String, info: NoticeInfo) {
        val notice = builder(Channel.Unsent, opening(info.copy(reply = reply))).setContentTitle(text(R.string.your_reply_wasnt_sent)).setContentText(reply)
        show(UUID.randomUUID().toString(), UNSENT, notice.setStyle(NotificationCompat.BigTextStyle().bigText(reply)).build())
    }

    /** For as long as it takes. A touch leads back to where the app was left. */
    fun sending(): Notification {
        val opens = PendingIntent.getActivity(app.context, 0, app.context.packageManager.getLaunchIntentForPackage(app.context.packageName), PendingIntent.FLAG_IMMUTABLE)
        return builder(Channel.Sending, opens).setContentTitle(Channel.Sending.title).setVisibility(NotificationCompat.VISIBILITY_PUBLIC).setProgress(0, 0, true).build()
    }

    // How they look

    private fun builder(channel: Channel, opens: PendingIntent): NotificationCompat.Builder {
        val hidden = NotificationCompat.Builder(app.context, channel.name).setSmallIcon(R.drawable.mark).setColor(app.context.getColor(R.color.brand)).setContentTitle(text(R.string.new_mail)).build()
        return NotificationCompat.Builder(app.context, channel.name)
            .setSmallIcon(R.drawable.mark).setColor(app.context.getColor(R.color.brand))
            .setCategory(NotificationCompat.CATEGORY_EMAIL)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE).setPublicVersion(hidden)
            .setContentIntent(opens).setAutoCancel(true)
    }

    private fun opening(info: NoticeInfo, place: Arriving.Place = Arriving.Place.Mail): PendingIntent =
        PendingIntent.getActivity(app.context, 0, info.on(place.intent), PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)

    /** What changes mail needs the owner of the phone, also on the lock screen. */
    private fun button(action: NoticeAction, info: NoticeInfo): NotificationCompat.Action {
        val intent = info.on(Intent(app.context, NoticeReceiver::class.java).setAction(action.name))
        // The system puts the answer in.
        val isOpen = if (action == NoticeAction.Reply && Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else if (action == NoticeAction.Reply) 0 else PendingIntent.FLAG_IMMUTABLE
        val act = PendingIntent.getBroadcast(app.context, 0, intent, PendingIntent.FLAG_UPDATE_CURRENT or isOpen)
        return NotificationCompat.Action.Builder(action.icon, action.title, act).setSemanticAction(action.meaning).setShowsUserInterface(false).apply {
            if (action != NoticeAction.Copy) setAuthenticationRequired(true)
            if (action == NoticeAction.Reply) addRemoteInput(RemoteInput.Builder(NoticeAction.WORDS).setLabel(text(R.string.write_a_reply)).build())
        }.build()
    }

    private fun show(tag: String?, kind: Int, notice: Notification) {
        if (!manager.areNotificationsEnabled()) return
        hasPosted = true
        try {
            manager.notify(tag, kind, notice)
        } catch (_: SecurityException) {
            // The user has just turned them off.
        }
    }

    // Tidying up

    fun remove(threads: Set<String>) {
        for (thread in threads) {
            manager.cancel(thread, LETTER)
            manager.cancel(thread, RETURNED)
        }
    }

    /**
     * Takes away what tells about mail that was read or moved, here or on another device, and puts the right
     * number on the icon.
     */
    suspend fun tidy() {
        if (IconBadge.isSupported) (if (app.prefs.badge) runCatching { app.core.unreadInboxCount() }.getOrNull() else 0)?.let(IconBadge::show)
        if (!hasPosted) return
        tidy(LETTER, onlyUnread = true)
        tidy(RETURNED, onlyUnread = false)
        bundle()
        hasPosted = manager.activeNotifications.isNotEmpty()
    }

    private suspend fun tidy(kind: Int, onlyUnread: Boolean) {
        val shown = manager.activeNotifications.filter { it.id == kind }.mapNotNullTo(HashSet()) { it.tag }
        if (shown.isEmpty()) return
        val query = ThreadQuery(folderRole = FolderRole.Inbox, onlyUnread = onlyUnread, limit = shown.size, threadIds = shown.toList())
        val there = runCatching { app.core.threads(query) }.getOrNull() ?: return
        for (thread in shown - there.mapTo(HashSet()) { it.id }) manager.cancel(thread, kind)
    }

    /** From two on, the letters of a mailbox lie together. */
    private fun bundle() {
        val shown = manager.activeNotifications
        val letters = shown.filter { it.id == LETTER }.groupingBy { it.notification.group }.eachCount()
        for (account in app.accounts) {
            val count = letters[account.id] ?: 0
            val isThere = shown.any { it.id == MAILBOX && it.tag == account.id }
            if (count == 0 && isThere) manager.cancel(account.id, MAILBOX)
            if (count < 2 || isThere) continue
            val notice = builder(Channel.Mail, opening(NoticeInfo(account = account.id)))
                .setContentTitle(app.name(account)).setContentText(text(R.string.new_mail)).setSubText(app.name(account))
            show(account.id, MAILBOX, notice.setGroup(account.id).setGroupSummary(true).setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN).build())
        }
    }

    /** The app is on the screen: "new mail" is no news there, and it tells itself what was not sent. */
    fun didReturn() {
        manager.cancel(PLAIN)
        for (mail in app.prefs.noticedUnsent) manager.cancel(mail, UNSENT)
    }

    // Permission

    /** Asks once there is a mailbox to hear from and nothing else on the screen, so that it is clear what for. */
    private suspend fun askForPermission() {
        if (Build.VERSION.SDK_INT < 33 || Launch.isDemo && Launch.scene != "lockscreen") return
        snapshotFlow { isGoodTimeToAsk }.mapLatest { isGood ->
            if (isGood) delay(1_200)
            isGood
        }.first { it }
        if (!app.prefs.askedToNotify) NotificationAccess.ask()
    }

    private val isGoodTimeToAsk
        get() = app.isReady && Presence.isInFront && !lock.isCovered && app.router.presented.isEmpty() &&
            (app.settings.newMailNotifications || app.settings.signInNotch) && app.accounts.any { app.prefs.notifyScopes[it.id] != Prefs.NotifyScope.None }
}
