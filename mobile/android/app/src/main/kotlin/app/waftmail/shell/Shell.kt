package app.waftmail.shell

import android.view.KeyEvent
import androidx.activity.OnBackPressedDispatcher
import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.systemBarsIgnoringVisibility
import androidx.compose.foundation.layout.union
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import androidx.navigationevent.NavigationEventDispatcher
import androidx.navigationevent.NavigationEventHandler
import androidx.navigationevent.NavigationEventInfo
import androidx.navigationevent.compose.LocalNavigationEventDispatcherOwner
import app.waftmail.mail.MailWebView
import app.waftmail.mail.PhotoLayer
import app.waftmail.mail.PhotoViewer
import app.waftmail.stores.AppModel
import app.waftmail.stores.Router
import app.waftmail.stores.app
import app.waftmail.ui.AtOnce
import app.waftmail.ui.Deck
import app.waftmail.ui.LocalDeck
import app.waftmail.ui.LocalFolds
import app.waftmail.ui.LocalIsCovered
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.MenuLayer
import app.waftmail.ui.NoteLayer
import app.waftmail.ui.QuestionLayer
import app.waftmail.ui.Room
import app.waftmail.ui.areKeysUsed
import app.waftmail.ui.colors
import app.waftmail.ui.menus
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay

/** The mailbox opens behind the launch screen, while the first page is built. */
@Composable
fun Root() {
    val phase = app.phase
    val focus = LocalFocusManager.current
    val back = LocalOnBackPressedDispatcherOwner.current?.onBackPressedDispatcher
    val keys = Modifier.onPreviewKeyEvent { event ->
        areKeysUsed = true
        val key = event.nativeKeyEvent
        back?.closes(key) == true || if (Pages.isCovered) staysOutside(key) else reachesTop(key, focus)
    }.keepsFocus()
    Box(Modifier.fillMaxSize().background(colors.paper).then(keys)) {
        if (phase is AppModel.Phase.Failed) OpeningFailure(phase.issue) else if (phase == AppModel.Phase.Ready || Pages.canBuildEarly) Shell()
        if (phase == AppModel.Phase.Ready) LaunchedEffect(Unit) { Pages.showScene() }
    }
}

/** Escape closes what is in front, but never the app. A text field would keep it for itself. */
fun OnBackPressedDispatcher.closes(key: KeyEvent): Boolean {
    if (key.keyCode != KeyEvent.KEYCODE_ESCAPE || !key.hasNoModifiers() || !hasEnabledCallbacks()) return false
    if (key.action == KeyEvent.ACTION_DOWN && key.repeatCount == 0) onBackPressed()
    return true
}

/** No key reaches the pages behind the lock, only the system's own do and the one that goes back. Those that press a button open the lock. */
private fun staysOutside(key: KeyEvent): Boolean {
    if (key.isSystem || key.keyCode == KeyEvent.KEYCODE_ESCAPE) return false
    if (key.action == KeyEvent.ACTION_UP && !key.isCanceled && key.keyCode in Presses) Pages.uncover()
    return true
}

/** The whole window: the pages and sheets, and above them the menus, the questions and the notes. */
@Composable
private fun Shell() {
    val density = LocalDensity.current
    val window = LocalWindowInfo.current.containerSize
    // Nothing moves when the system's bars go for a photo or a login code.
    val insets = WindowInsets.systemBarsIgnoringVisibility.union(WindowInsets.displayCutout)
    val edges = with(density) {
        Edges(
            insets.getLeft(density, LayoutDirection.Ltr).toDp(), insets.getTop(density).toDp(), insets.getRight(density, LayoutDirection.Ltr).toDp(),
            insets.getBottom(density).toDp(),
        )
    }
    val folds = rememberFolds()
    val listWidth = app.prefs.listWidth.takeIf { it > 0 }?.dp
    val plan = with(density) { remember(window, density, folds, listWidth) { plan(window.width.toDp(), window.height.toDp(), folds, listWidth) } }
    val router = app.router
    AtOnce(plan) { router.reshape(plan.right != null, plan.sidebar != null, plan.writesOnPage, plan.asksOnPage) }
    // So that the first letter opens at once.
    val isCalm = app.accounts.isNotEmpty() && router.presented.isEmpty()
    val owner = LocalLifecycleOwner.current
    LaunchedEffect(isCalm, owner) {
        if (isCalm) owner.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            delay(1_000)
            MailWebView.prepareCalmly()
        }
    }
    val motion = remember { arrayOfNulls<BackMotion>(1) }
    GoingBack { motion[0] }
    val room = with(density) { Room(window.width.toDp(), window.height.toDp(), edges.left, edges.top, edges.right, edges.bottom) }
    val deck = remember { Deck() }
    CompositionLocalProvider(LocalFolds provides folds, LocalRoom provides room, LocalDeck provides deck.takeIf { plan.form == Form.Laptop }) {
        Behind { Stage(router, plan, edges, onListWidth = { app.prefs.listWidth = it?.value?.toInt() ?: 0 }, back = { motion[0] = it }) }
        val floor = with(density) { (if (plan.fold?.isUpright == true) plan.fold.end.roundToPx() else 0)..window.width }
        val fold = with(density) { plan.fold?.takeIf { !it.isUpright }?.let { it.start.roundToPx()..it.end.roundToPx() } }
        Layer({ PhotoViewer.showing }) { PhotoLayer() }
        Box(Modifier.layer(null)) { NoteLayer(floor, fold) }
        Layer({ menus.open }) { MenuLayer(fold) }
        Layer({ app.toasts.question }) { QuestionLayer(floor, fold?.let { it.last..window.height }) }
        Pages.Overlay()
    }
    LeadsScreenReader { router.stack.map { (it as? Router.Step) ?: it.key } + listOfNotNull(PhotoViewer.showing, menus.open, app.toasts.question) }
}

/** Behind the lock, a photo, a menu or a question, the pages are not there for a screen reader either. */
@Composable
private fun Behind(pages: @Composable () -> Unit) {
    val isBlocked = Pages.isCovered || PhotoViewer.showing != null || menus.open != null || app.toasts.question != null
    CompositionLocalProvider(LocalIsCovered provides isBlocked) { Box(if (isBlocked) Modifier.clearAndSetSemantics {} else Modifier) { pages() } }
}

/** Going back means [act], even where it would put the keyboard away first. */
@Composable
private fun BackBeforeKeyboard(act: () -> Unit) {
    val dispatcher = LocalNavigationEventDispatcherOwner.current?.navigationEventDispatcher ?: return
    DisposableEffect(dispatcher, act) {
        val handler = object : NavigationEventHandler<NavigationEventInfo>(NavigationEventInfo.None, true) {
            override fun onBackCompleted() = act()
        }
        dispatcher.addHandler(handler, NavigationEventDispatcher.PRIORITY_OVERLAY)
        onDispose(handler::remove)
    }
}

/** The gesture for going back closes what is on top: a menu, a question, or the page or sheet that was opened last. */
@Composable
private fun GoingBack(motion: () -> BackMotion?) {
    val router = app.router
    if (menus.open != null) BackBeforeKeyboard(menus::close) else if (app.toasts.question != null) BackBeforeKeyboard { app.toasts.question = null }
    // On the welcome page, which covers the others, going back leaves the app.
    val isWelcoming = app.accounts.isEmpty() && router.presented.isEmpty()
    PredictiveBackHandler(router.canGoBack && !isWelcoming) { gesture ->
        try {
            gesture.collect { motion()?.follow(it.progress) }
            val closed = router.back()
            // In a window beside this one, the other app is in view already.
            if (closed is Router.Presented && closed.isGuest) app.activity?.takeIf { !it.isInMultiWindowMode }?.moveTaskToBack(true)
        } catch (cancelled: CancellationException) {
            motion()?.finish(false)
            throw cancelled
        }
    }
}
