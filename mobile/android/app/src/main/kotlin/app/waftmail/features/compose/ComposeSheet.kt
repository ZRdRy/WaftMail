package app.waftmail.features.compose

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.snapshotFlow
import app.waftmail.features.compose.page.ComposePage
import app.waftmail.stores.Composition
import app.waftmail.stores.app
import app.waftmail.ui.LocalSheet
import kotlinx.coroutines.flow.first

/**
 * Writing a message, on a sheet or beside the mail. Pulled down, the sheet puts the message aside at the
 * bottom of the lists.
 */
@Composable
fun ComposeSheet(composition: Composition) {
    val page = LocalSheet.current?.id ?: return
    val model = remember(page) { ComposeDesk.model(composition, page) }
    fun isPresented() = app.router.presented.any { it.id == page }
    LaunchedEffect(model) {
        snapshotFlow { isPresented() }.first { !it }
        ComposeDesk.didClose(model)
    }
    DisposableEffect(model) {
        onDispose {
            if (!isPresented()) ComposeDesk.didClose(model)
            model.keyboard.leave()
        }
    }
    ComposePage(model, page)
}
