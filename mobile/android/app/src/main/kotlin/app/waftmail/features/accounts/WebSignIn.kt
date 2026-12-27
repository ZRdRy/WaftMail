package app.waftmail.features.accounts

import android.app.ActivityManager
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.net.toUri
import androidx.core.util.Consumer
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.LifecycleOwner
import app.waftmail.MainActivity
import app.waftmail.R
import app.waftmail.core.Account
import app.waftmail.core.CoreEvent
import app.waftmail.core.ProviderKind
import app.waftmail.stores.app
import app.waftmail.ui.text
import java.net.Socket
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** A page of a mail service, in a tab of the user's own browser that lies over Waft in the same task. */
object WebTab {
    /** Whether there was a browser to open it. */
    fun open(address: String): Boolean {
        val scheme = when (app.settings.theme) {
            "light" -> 1
            "dark" -> 2
            else -> 0
        }
        // What `androidx.browser` would put into it: the session, even an empty one, asks for a tab.
        val extras = Bundle().apply {
            putBinder("android.support.customtabs.extra.SESSION", null)
            putInt("androidx.browser.customtabs.extra.COLOR_SCHEME", scheme)
        }
        try {
            app.activity?.startActivity(Intent(Intent.ACTION_VIEW, address.toUri()).addCategory(Intent.CATEGORY_BROWSABLE).putExtras(extras)) ?: return false
        } catch (_: ActivityNotFoundException) {
            app.toasts.show(text(R.string.no_app_can_open_this_link), R.drawable.ic_error)
            return false
        }
        return true
    }
}

/**
 * Signing in on the web page of a mail service.
 *
 * The mail code hands out the address of that page and then listens on a port of this phone for the page's
 * answer. The page tells nobody when the user closes it, but Waft is in front again then.
 */
object WebSignIn {
    /** One go at it. */
    private class Run {
        var page: String? = null
        var wasClosed = false
    }

    /** The latest sign-in, until the mail code is done with it. */
    private var current: Run? = null
        set(value) {
            field = value
            app.isAwaitingPage = value != null
        }

    /** The page lies over Waft. */
    var isOpen by mutableStateOf(false)
        private set

    private val listening by lazy {
        app.onEvent { event ->
            val run = current
            if (event !is CoreEvent.OpenUrl || run == null || !event.url.startsWith("https://")) return@onEvent
            if (run.wasClosed) decline(event.url) else open(event.url, run)
        }
    }

    /**
     * Signs in and returns the mailbox, or `null` when the user closed the page. [accountId] names a
     * mailbox to let in again, instead of adding one.
     */
    suspend fun run(provider: ProviderKind, color: String? = null, accountId: String? = null): Account? {
        listening
        val run = Run()
        current = run
        try {
            return app.core.signIn(provider, color, accountId)
        } catch (error: Exception) {
            if (run.wasClosed) return null
            throw error
        } finally {
            if (current === run) {
                current = null
                comeBack()
            }
        }
    }

    /**
     * The user turned away from the page. Answers in its place, so that the mail code stops waiting. If the
     * page has answered already, this comes too late and the sign-in goes on.
     */
    fun close() {
        val run = current ?: return
        if (run.wasClosed) return
        run.wasClosed = true
        run.page?.let(::decline)
    }

    private fun open(page: String, run: Run) {
        val activity = app.activity as? ComponentActivity ?: return close()
        run.page = page
        if (!WebTab.open(page)) return close()
        // Whoever comes back from the app with their code through Waft's icon still needs the page, but Android has closed it.
        var isWanted = false
        val icon = Consumer<Intent> { isWanted = it.action == Intent.ACTION_MAIN }
        activity.addOnNewIntentListener(icon)
        activity.lifecycle.addObserver(object : LifecycleEventObserver {
            override fun onStateChanged(source: LifecycleOwner, event: Lifecycle.Event) {
                if (event == Lifecycle.Event.ON_STOP) isOpen = isCovered(activity)
                // A browser that knows no tabs has a task of its own: looking at Waft closes nothing there.
                if (event != Lifecycle.Event.ON_RESUME || !isOpen && current === run) return
                source.lifecycle.removeObserver(this)
                activity.removeOnNewIntentListener(icon)
                isOpen = false
                if (current === run) if (isWanted) open(page, run) else close()
            }
        })
    }

    /** Something else lies on top of [activity], in its own task. */
    private fun isCovered(activity: ComponentActivity): Boolean =
        activity.getSystemService(ActivityManager::class.java).appTasks.mapNotNull { it.taskInfo }.any { it.taskId == activity.taskId && it.numActivities > 1 }

    /** Closes the page, which has done its part. */
    private fun comeBack() {
        val activity = app.activity ?: return
        if (isOpen) activity.startActivity(Intent(activity, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP))
    }

    private fun decline(page: String) {
        val address = page.toUri()
        val answer = (address.getQueryParameter("redirect_uri") ?: return).toUri()
        val state = address.getQueryParameter("state") ?: return
        if (answer.port !in 1..65535) return
        app.scope.launch(Dispatchers.IO) {
            runCatching {
                Socket("127.0.0.1", answer.port).use {
                    it.soTimeout = 3_000
                    val request = "GET ${answer.path}?error=access_denied&state=${Uri.encode(state)} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
                    it.getOutputStream().write(request.toByteArray())
                    it.getInputStream().read()
                }
            }
        }
    }

    /** Shows [page] as the page of a sign-in that nobody finishes, for a picture. */
    suspend fun rehearse(page: String): Account? {
        val run = Run()
        current = run
        open(page, run)
        while (!run.wasClosed) delay(100)
        if (current === run) current = null
        return null
    }
}
