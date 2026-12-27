package app.waftmail.features.settings.services

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.waftmail.R
import app.waftmail.core.CoreEvent
import app.waftmail.core.CoreText
import app.waftmail.stores.app
import app.waftmail.ui.text
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** What the sorting model is doing, as the mail code reports it. One for the whole app, since events are heard for as long as it runs. */
object SortingStatus {
    /** Shown only once it takes a moment: a few messages are sorted before anyone could read it. */
    var isWorking by mutableStateOf(false)
        private set

    /** Why sorting stopped, in words the user can act on. */
    var error by mutableStateOf<String?>(null)
        private set

    /** When mail was last sorted, and how much. */
    var sortedAt by mutableStateOf<Long?>(null)
        private set
    var sorted by mutableIntStateOf(0)
        private set

    /** Older mail is being sorted. */
    var isBackfilling by mutableStateOf(false)
        private set
    var isRetrying by mutableStateOf(false)
        private set
    private var working: Job? = null

    init {
        app.onEvent { if (it == CoreEvent.DecisionStatusChanged) app.scope.launch { load() } }
    }

    suspend fun load() {
        val status = runCatching { app.core.decisionStatus() }.getOrNull() ?: return
        error = status.error?.let(CoreText::localized)
        sortedAt = status.checkedAt.takeIf { status.decided > 0 }
        sorted = status.decided
        if (!status.working) isRetrying = false
        show(status.working)
        val goesOn = runCatching { app.core.decisionBackfill() }.getOrDefault(false)
        if (isBackfilling && !goesOn && error == null) app.toasts.show(text(R.string.recent_messages_sorted), R.drawable.ic_auto_awesome)
        isBackfilling = goesOn
    }

    private fun show(isWorking: Boolean) {
        if (!isWorking) {
            working?.cancel()
            working = null
            this.isWorking = false
        } else if (working == null) {
            working = app.scope.launch {
                delay(400)
                this@SortingStatus.isWorking = true
            }
        }
    }

    fun retry() {
        isRetrying = true
        app.attempt {
            try {
                app.core.retryDecision()
            } catch (error: Exception) {
                isRetrying = false
                throw error
            }
        }
    }

    fun toggleBackfill() {
        val start = !isBackfilling
        isBackfilling = start
        app.attempt {
            try {
                app.core.decisionBackfill(start)
            } catch (error: Exception) {
                isBackfilling = !start
                throw error
            }
        }
    }
}
