package app.waftmail.features.settings

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import app.waftmail.stores.app
import app.waftmail.ui.LocalPage

/** [come] runs each time the page shows, [go] when another one covers it or it is closed. */
@Composable
fun WhileInView(come: suspend () -> Unit, go: () -> Unit) {
    val page = LocalPage.current ?: return
    val isInView = app.router.isInView(page)
    val leave by rememberUpdatedState(go)
    LaunchedEffect(isInView) { if (isInView) come() }
    DisposableEffect(isInView) { onDispose { if (isInView) leave() } }
}
