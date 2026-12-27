package app.waftmail.mail

import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.AnimationState
import androidx.compose.animation.core.VectorConverter
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.animateDecay
import androidx.compose.animation.core.animateValueAsState
import androidx.compose.animation.core.exponentialDecay
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.PagerState
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.lerp
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.ui.BlankState
import app.waftmail.ui.Haptic
import app.waftmail.ui.LocalFolds
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.Motion
import app.waftmail.ui.RoundButton
import app.waftmail.ui.Semibold
import app.waftmail.ui.Slide
import app.waftmail.ui.Spinner
import app.waftmail.ui.SystemBars
import app.waftmail.ui.Text
import app.waftmail.ui.WaftTheme
import app.waftmail.ui.pressable
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.str
import app.waftmail.ui.text
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch

/**
 * Photos on the whole screen: swipe to the next one, pinch or tap twice to look closer, drag down to put
 * them away. On a display that is folded, the photo stands on one half like in a frame, and all of them
 * lie on the other.
 */
object PhotoViewer {
    /** [sender] is written below the photo. */
    @Stable
    class Showing(val photos: List<Photo>, val first: Int, val sender: String)

    var showing by mutableStateOf<Showing?>(null)
        private set

    /** The one on its way from its tile, or back there. */
    var away by mutableStateOf<String?>(null)
        internal set

    /** The tiles on the page behind. */
    internal val places = HashMap<String, LayoutCoordinates>()

    internal fun place(photo: Photo): Rect? = places[photo.id]?.takeIf { it.isAttached }?.boundsInWindow()?.takeIf { it.width > 8 && it.height > 8 }

    fun show(photos: List<Photo>, first: Int, sender: String) {
        showing = Showing(photos, first, sender)
    }

    internal fun close() {
        showing = null
        away = null
    }
}

/** In front of everything while photos are looked at. */
@Composable
fun PhotoLayer() {
    val showing = PhotoViewer.showing ?: return
    key(showing) { WaftTheme(isDark = true) { Viewer(showing) } }
}

/** A photo between its tile and the screen. */
private class Flight(val picture: ImageBitmap, val from: Rect, val to: Rect, val corner: Float, val isBack: Boolean)

@Composable
private fun Viewer(showing: PhotoViewer.Showing) {
    val density = LocalDensity.current
    val window = LocalWindowInfo.current.containerSize
    val room = LocalRoom.current
    val scope = rememberCoroutineScope()
    val fold = LocalFolds.current.firstOrNull { it.isBent }
    val all = Rect(0f, 0f, window.width.toFloat(), window.height.toFloat())
    val frame = with(density) {
        when {
            fold == null -> all
            fold.isUpright -> all.copy(left = fold.end.toPx())
            else -> all.copy(bottom = fold.start.toPx())
        }
    }
    val stage by animateValueAsState(frame, Rect.VectorConverter, Motion.standard())
    val pager = rememberPagerState(showing.first) { showing.photos.size }
    val photo = showing.photos[pager.currentPage]
    var showsControls by remember { mutableStateOf(true) }
    var isClose by remember { mutableStateOf(false) }

    // On its way in and out, the photo is drawn by itself; the black behind it comes and goes with it.
    val open = remember { Slide(0f, scope) }
    val pull = remember { Pull(scope) }
    val corner = with(density) { 6.dp.toPx() }
    var flight by remember {
        val first = showing.photos[showing.first]
        val picture = PhotoStore.known(first)
        val place = PhotoViewer.place(first)
        mutableStateOf(if (picture == null || place == null) null else Flight(picture, place, picture.fitted(frame), corner, false))
    }
    fun leave() {
        if (flight?.isBack == true) return
        val picture = PhotoStore.known(photo)
        val place = PhotoViewer.place(photo)
        showsControls = false
        if (picture != null && place != null) {
            val now = pull.moved(picture.fitted(frame), frame)
            PhotoViewer.away = photo.id
            flight = Flight(picture, place, now, corner, true)
            open.put(pull.light)
        }
        open.go(0f, spec = Motion.spring(0.32)) { PhotoViewer.close() }
    }
    LaunchedEffect(Unit) {
        if (flight != null) PhotoViewer.away = photo.id
        open.go(1f, spec = Motion.spring(0.36)) {
            flight = null
            PhotoViewer.away = null
        }
    }
    DisposableEffect(Unit) {
        SystemBars.areOnBlack = true
        onDispose {
            SystemBars.areOnBlack = false
            SystemBars.areHidden = false
        }
    }
    LaunchedEffect(showsControls, flight?.isBack) { SystemBars.areHidden = !showsControls && flight?.isBack != true }
    LaunchedEffect(pager) { snapshotFlow { pager.currentPage }.drop(1).collect { Haptic.tick() } }
    PredictiveBackHandler { gesture ->
        try {
            gesture.collect { pull.lean(it.progress) }
            leave()
        } catch (cancelled: CancellationException) {
            pull.back()
            throw cancelled
        }
    }

    val keys = remember { FocusRequester() }
    LaunchedEffect(Unit) { keys.requestFocus() }
    Box(
        Modifier.fillMaxSize()
            .drawBehind { drawRect(Color.Black, alpha = (if (flight == null) open.value * pull.light else open.value).coerceIn(0f, 1f)) }
            // Nothing below hears a touch.
            .pointerInput(Unit) { awaitEachGesture { awaitFirstDown(requireUnconsumed = false) } }
            .focusRequester(keys).focusable()
            .onKeyEvent { event ->
                val by = when (event.key) {
                    Key.DirectionRight, Key.J -> 1
                    Key.DirectionLeft, Key.K -> -1
                    else -> return@onKeyEvent false
                }
                if (event.type == KeyEventType.KeyDown) scope.launch { pager.animateScrollToPage((pager.currentPage + by).coerceIn(showing.photos.indices)) }
                true
            },
    ) {
        if (fold != null) {
            val table = with(density) { if (fold.isUpright) all.copy(right = fold.start.toPx()) else all.copy(top = fold.end.toPx()) }
            val edges = if (fold.isUpright) PaddingValues(room.left + 20.dp, room.top + 64.dp, 20.dp, room.bottom + 20.dp) else PaddingValues(room.left + 20.dp, 4.dp, room.right + 20.dp, room.bottom + 20.dp)
            Box(Modifier.at(table).graphicsLayer { alpha = open.value * pull.light }) { Table(showing, pager, edges) { Caption(showing, pager) } }
        }
        Box(Modifier.at(stage).graphicsLayer { alpha = if (flight == null) open.value else 0f }) {
            Pages(showing, pager, pull, isClose, { isClose = it }, onTap = { showsControls = !showsControls }, onLeave = ::leave)
        }
        flight?.let { Flying(it, open) }
        val shows = showsControls && flight == null && !pull.isPulled
        Fading(shows, Modifier.fillMaxWidth().padding(room.left + 16.dp, room.top + 8.dp, room.right + 16.dp)) { Controls(photo, ::leave) }
        Fading(shows && fold == null, Modifier.align(Alignment.BottomCenter).padding(room.left + 24.dp, 0.dp, room.right + 24.dp, room.rise)) { Caption(showing, pager) }
    }
}

/** Stands in this part of the window. */
private fun Modifier.at(place: Rect) = layout { content, _ ->
    val placed = content.measure(Constraints.fixed(place.width.roundToInt().coerceAtLeast(0), place.height.roundToInt().coerceAtLeast(0)))
    layout(placed.width, placed.height) { placed.place(place.left.roundToInt(), place.top.roundToInt()) }
}

@Composable
private fun Fading(isShown: Boolean, modifier: Modifier, content: @Composable () -> Unit) =
    AnimatedVisibility(isShown, modifier, enter = fadeIn(tween(180)), exit = fadeOut(tween(160))) { content() }

@Composable
private fun Flying(flight: Flight, open: Slide) {
    val shape = remember(flight) { Path() }
    Box(Modifier.fillMaxSize().drawBehind {
        val frame = lerp(flight.from, flight.to, open.value)
        val corner = flight.corner * (1 - open.value).coerceIn(0f, 1f)
        shape.reset()
        shape.addRoundRect(RoundRect(frame, CornerRadius(corner)))
        clipPath(shape) { drawCovering(flight.picture, frame) }
    })
}

// Putting it away

/** How far the photo was pulled from its place. */
@Stable
private class Pull(private val scope: CoroutineScope) {
    private var x by mutableFloatStateOf(0f)
    private var y by mutableFloatStateOf(0f)

    /** As far as the gesture for going back has come. */
    private var leaning by mutableFloatStateOf(0f)
    private var height = 1f
    private var journey: Job? = null

    val isPulled get() = x != 0f || y != 0f
    private val part get() = (abs(y) / height).coerceIn(0f, 1f)
    val scale get() = (1 - 0.35f * part) * (1 - 0.1f * leaning)

    /** How much of the black is left behind it. */
    val light get() = (1 - 1.3f * part).coerceIn(0f, 1f) * (1 - 0.35f * leaning)

    fun by(change: Offset, height: Float) {
        journey?.cancel()
        this.height = height.coerceAtLeast(1f)
        x += change.x
        y += change.y
    }

    fun lean(progress: Float) {
        leaning = progress
    }

    /** Lets go: true when it goes. */
    fun goes(velocity: Float) = velocity > 900 || y > height * 0.16f && velocity > -300

    fun back() {
        journey?.cancel()
        val from = Triple(x, y, leaning)
        journey = scope.launch {
            animate(1f, 0f, animationSpec = Motion.standard()) { left, _ ->
                x = from.first * left
                y = from.second * left
                leaning = from.third * left
            }
        }
    }

    fun Modifier.pulled() = graphicsLayer {
        translationX = x
        translationY = y
        scaleX = scale
        scaleY = scale
    }

    /** Where something that stands at [place] in [frame] is now. */
    fun moved(place: Rect, frame: Rect): Rect {
        val middle = frame.center + Offset(x, y) + (place.center - frame.center) * scale
        val half = Offset(place.width, place.height) * (scale / 2)
        return Rect(middle - half, middle + half)
    }
}

@Composable
private fun Pages(
    showing: PhotoViewer.Showing, pager: PagerState, pull: Pull, isClose: Boolean, onClose: (Boolean) -> Unit, onTap: () -> Unit, onLeave: () -> Unit,
) = HorizontalPager(
    pager, with(pull) { Modifier.pulled().fillMaxSize() }, pageSpacing = 16.dp, beyondViewportPageCount = 1, userScrollEnabled = !isClose, key = { showing.photos[it].id },
) { page ->
    val photo = showing.photos[page]
    var picture by remember { mutableStateOf(PhotoStore.known(photo)) }
    var hasFailed by remember { mutableStateOf(false) }
    val isNear = abs(page - pager.settledPage) <= 1
    LaunchedEffect(isNear) {
        if (!isNear) return@LaunchedEffect
        // What the grid shows is there at once; the sharp picture follows.
        PhotoStore.picture(photo, PhotoStore.Size.Full, isWanted = true)?.let { picture = it }
        hasFailed = picture == null
    }
    val name = photo.name
    Box(Modifier.fillMaxSize().semantics { contentDescription = name; role = Role.Image }, Alignment.Center) {
        val shown = picture
        when {
            shown != null -> Zooming(shown, pull, page == pager.settledPage, onClose, onTap, onLeave)
            hasFailed -> BlankState(str(R.string.cant_open_this_photo_right_now))
            else -> Spinner(color = Color.White)
        }
    }
}

/** How close a photo is looked at, and which part of it is in the middle. */
@Stable
private class Closeness(private val scope: CoroutineScope) {
    var scale by mutableFloatStateOf(1f)
        private set
    var x by mutableFloatStateOf(0f)
        private set
    var y by mutableFloatStateOf(0f)
        private set
    private var journey: Job? = null

    /** The room there is, and what the whole photo takes of it. */
    var room = Size.Zero
    var fitted = Size.Zero
    val isClose get() = scale > 1.01f

    private fun reachX(scale: Float) = maxOf(0f, (fitted.width * scale - room.width) / 2)
    private fun reachY(scale: Float) = maxOf(0f, (fitted.height * scale - room.height) / 2)

    fun stop() = journey?.cancel()

    /** [focus] counts from the middle of the room: what is there stays under the fingers. */
    fun by(focus: Offset, pan: Offset, zoom: Float) {
        val before = scale
        // Beyond the ends it only gives a little.
        val gives = scale * zoom < 1 || scale * zoom > MOST
        scale = (scale * if (gives) 1 + (zoom - 1) * 0.4f else zoom).coerceIn(0.5f, MOST * 1.6f)
        val change = scale / before
        x = focus.x - (focus.x - x) * change + pan.x * if (abs(x) > reachX(scale) && x * pan.x > 0) 0.35f else 1f
        y = focus.y - (focus.y - y) * change + pan.y * if (abs(y) > reachY(scale) && y * pan.y > 0) 0.35f else 1f
    }

    private suspend fun go(scale: Float, x: Float, y: Float) {
        val (fromScale, fromX, fromY) = Triple(this.scale, this.x, this.y)
        animate(0f, 1f, animationSpec = Motion.spring(0.34)) { part, _ ->
            this.scale = fromScale + (scale - fromScale) * part
            this.x = fromX + (x - fromX) * part
            this.y = fromY + (y - fromY) * part
        }
    }

    /** After the fingers: on with the throw, and back inside what there is to see. */
    fun settle(velocity: Velocity) {
        journey?.cancel()
        journey = scope.launch {
            val goal = scale.coerceIn(1f, MOST)
            val (reachX, reachY) = reachX(goal) to reachY(goal)
            val change = goal / scale
            if (change != 1f || abs(x) > reachX || abs(y) > reachY) {
                return@launch go(goal, (x * change).coerceIn(-reachX, reachX), (y * change).coerceIn(-reachY, reachY))
            }
            launch { glide(x, velocity.x, reachX) { x = it } }
            launch { glide(y, velocity.y, reachY) { y = it } }
        }
    }

    private suspend fun glide(from: Float, velocity: Float, reach: Float, put: (Float) -> Unit) {
        if (abs(velocity) < 60 || reach == 0f) return
        AnimationState(from, velocity).animateDecay(exponentialDecay(1.4f)) {
            put(value.coerceIn(-reach, reach))
            if (abs(value) > reach) cancelAnimation()
        }
    }

    fun toggle(focus: Offset) {
        journey?.cancel()
        journey = scope.launch {
            if (isClose) return@launch go(1f, 0f, 0f)
            val scale = maxOf(2.5f, minOf(MOST, maxOf(room.width / fitted.width, room.height / fitted.height)))
            go(scale, (focus.x * (1 - scale)).coerceIn(-reachX(scale), reachX(scale)), (focus.y * (1 - scale)).coerceIn(-reachY(scale), reachY(scale)))
        }
    }

    fun reset() {
        journey?.cancel()
        scale = 1f
        x = 0f
        y = 0f
    }

    private companion object {
        const val MOST = 5f
    }
}

@Composable
private fun Zooming(picture: ImageBitmap, pull: Pull, isCurrent: Boolean, onClose: (Boolean) -> Unit, onTap: () -> Unit, onLeave: () -> Unit) {
    val scope = rememberCoroutineScope()
    val closeness = remember { Closeness(scope) }
    val tap by rememberUpdatedState(onTap)
    val leave by rememberUpdatedState(onLeave)
    val close by rememberUpdatedState(onClose)
    // The one that was left is whole again when the reader comes back to it.
    LaunchedEffect(isCurrent) { if (isCurrent) snapshotFlow { closeness.isClose }.collect { close(it) } else closeness.reset() }
    Box(
        Modifier.fillMaxSize()
            .pointerInput(Unit) { detectTapGestures(onDoubleTap = { closeness.toggle(it - Offset(size.width / 2f, size.height / 2f)) }, onTap = { tap() }) }
            .pointerInput(Unit) { looksCloser(closeness, pull) { leave() } }
            .graphicsLayer {
                scaleX = closeness.scale
                scaleY = closeness.scale
                translationX = closeness.x
                translationY = closeness.y
            }
            .drawBehind {
                val all = Rect(Offset.Zero, size)
                val place = picture.fitted(all)
                closeness.room = size
                closeness.fitted = place.size
                drawCovering(picture, place)
            },
    )
}

/** Two fingers look closer, one moves a photo that is close, and pulls down one that is not. */
private suspend fun PointerInputScope.looksCloser(closeness: Closeness, pull: Pull, leave: () -> Unit) = awaitEachGesture {
    awaitFirstDown(requireUnconsumed = false)
    closeness.stop()
    val tracker = VelocityTracker()
    var way = Offset.Zero
    var isPulling = false
    var isMoving = false
    val middle = Offset(size.width / 2f, size.height / 2f)
    while (true) {
        val event = awaitPointerEvent()
        val fingers = event.changes.count { it.pressed }
        if (fingers == 0) break
        if (event.changes.any { it.isConsumed } && !isMoving && !isPulling) return@awaitEachGesture
        if (fingers > 1 && !isPulling) {
            isMoving = true
            closeness.by(event.calculateCentroid(useCurrent = false) - middle, event.calculatePan(), event.calculateZoom())
            tracker.resetTracking()
            event.changes.forEach { it.consume() }
            continue
        }
        val change = event.changes.first { it.pressed }
        val by = change.positionChange()
        // The page moves along with what is pulled, so the finger is followed where it is on the glass.
        way += by
        tracker.addPosition(change.uptimeMillis, way)
        if (!isMoving && !isPulling) {
            if (way.getDistance() < viewConfiguration.touchSlop) continue
            if (closeness.isClose) isMoving = true else if (way.y > 0 && way.y > abs(way.x) * 1.2f) isPulling = true else return@awaitEachGesture
        }
        if (isPulling) pull.by(by, size.height.toFloat()) else closeness.by(Offset.Zero, by, 1f)
        change.consume()
    }
    val velocity = tracker.calculateVelocity()
    when {
        isPulling -> if (pull.goes(velocity.y)) leave() else pull.back()
        isMoving -> closeness.settle(velocity)
    }
}

// What stands around it

@Composable
private fun Controls(photo: Photo, close: () -> Unit) = Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
    RoundButton(R.drawable.ic_close, str(R.string.close), onClick = close)
    val attachment = photo.attachment ?: return@Row
    val menu = rememberMenu {
        item(text(R.string.save_to_photos), R.drawable.ic_image) { MailFiles.savePhotos(listOf(attachment)) }
        item(text(R.string.save_to_downloads), R.drawable.ic_download) { MailFiles.save(listOf(attachment)) }
        item(text(R.string.share), R.drawable.ic_share) { MailFiles.share(attachment) }
    }
    RoundButton(R.drawable.ic_share, str(R.string.share_2), menu.anchor, onClick = menu::open)
}

@Composable
private fun Caption(showing: PhotoViewer.Showing, pager: PagerState) = Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(2.dp), Alignment.CenterHorizontally) {
    val photo = showing.photos[pager.currentPage]
    if (showing.sender.isNotEmpty()) Text(showing.sender, size = 17.sp, weight = Semibold, color = Color.White, lines = 1)
    val place = if (showing.photos.size > 1) " · ${pager.currentPage + 1} / ${showing.photos.size}" else ""
    Text(photo.name + place, size = 13.5.sp, color = Color.White.copy(alpha = 0.65f), lines = 1, hasEvenDigits = true)
}

/** All photos of the message, laid out to choose the one that stands in the frame. */
@Composable
private fun Table(showing: PhotoViewer.Showing, pager: PagerState, edges: PaddingValues, caption: @Composable () -> Unit) {
    val scope = rememberCoroutineScope()
    LazyVerticalGrid(
        GridCells.Adaptive(112.dp), Modifier.fillMaxSize(), contentPadding = edges, horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        item(span = { GridItemSpan(maxLineSpan) }) { Box(Modifier.padding(top = 14.dp, bottom = 10.dp)) { caption() } }
        if (showing.photos.size > 1) {
            itemsIndexed(showing.photos, key = { _, photo -> photo.id }) { index, photo ->
                val isShown = index == pager.targetPage
                Box(Modifier.pressable { scope.launch { pager.animateScrollToPage(index, animationSpec = Motion.standard()) } }.semantics { contentDescription = photo.name }.aspectRatio(1f).clip(RoundedCornerShape(14.dp))) {
                    TableTile(photo, isShown)
                }
            }
        }
    }
}

@Composable
private fun BoxScope.TableTile(photo: Photo, isShown: Boolean) {
    var picture by remember { mutableStateOf(PhotoStore.known(photo)) }
    LaunchedEffect(Unit) { if (picture == null) picture = PhotoStore.picture(photo, PhotoStore.Size.Small) }
    Box(Modifier.matchParentSize().drawWithContent {
        drawRect(Color.White, alpha = 0.12f)
        picture?.let { drawCovering(it, Rect(Offset.Zero, size)) }
        val line = 3.dp.toPx()
        if (isShown) drawRoundRect(Color.White, Offset(line / 2, line / 2), Size(size.width - line, size.height - line), CornerRadius(14.dp.toPx() - line / 2), Stroke(line))
    })
}
