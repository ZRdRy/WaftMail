package app.waftmail.features.accounts

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.waftmail.stores.app
import app.waftmail.ui.Haptic
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** Runs one thing at a time for a page or a sheet, and keeps what went wrong with it. It goes on when that is left. */
@Stable
class SheetJob {
    var isRunning by mutableStateOf(false)
        private set
    var issue by mutableStateOf<ConnectionIssue?>(null)

    /** [explain] puts an error into plain words. */
    fun run(explain: (Throwable) -> ConnectionIssue, work: suspend () -> Unit) {
        if (isRunning) return
        isRunning = true
        issue = null
        app.scope.launch {
            try {
                work()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                issue = if (error is Obstacle) error.issue else explain(error)
                Haptic.warning()
            } finally {
                isRunning = false
            }
        }
    }
}
