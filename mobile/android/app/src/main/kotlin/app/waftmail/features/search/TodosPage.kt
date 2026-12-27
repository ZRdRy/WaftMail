package app.waftmail.features.search

import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.stores.Route
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.ThreadRef
import app.waftmail.stores.app
import app.waftmail.ui.BarTitle
import app.waftmail.ui.BlankState
import app.waftmail.ui.Bold
import app.waftmail.ui.ButtonKind
import app.waftmail.ui.Field
import app.waftmail.ui.Haptic
import app.waftmail.ui.Icon
import app.waftmail.ui.Keys
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.Motion
import app.waftmail.ui.PageBar
import app.waftmail.ui.RoundButton
import app.waftmail.ui.Segments
import app.waftmail.ui.SwipedRow
import app.waftmail.ui.Swiping
import app.waftmail.ui.Text
import app.waftmail.ui.WideButton
import app.waftmail.ui.cardRow
import app.waftmail.ui.colors
import app.waftmail.ui.plural
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.scrolled
import app.waftmail.ui.sky
import app.waftmail.ui.str
import app.waftmail.ui.swipesRows
import app.waftmail.ui.text
import app.waftmail.ui.underBars
import kotlinx.coroutines.launch

/** The things to do that were found in the mail or written down by hand. */
@Composable
fun TodosPage() {
    val model = remember { app.router.memory(Route.Todos) { TodosModel() } }
    val swiping = remember(model) {
        Swiping { row, toRight ->
            val item = model.items?.firstOrNull { it.id == row } ?: return@Swiping null
            if (toRight) emptyList() else listOf(removal { model.remove(listOf(item), text(R.string.to_do_removed)) })
        }
    }
    val room = LocalRoom.current
    val keyboard = LocalFocusManager.current
    LaunchedEffect(model, app.todosRevision) { model.refresh() }
    model.place.HidesKeyboard()
    fun openSettings() {
        keyboard.clearFocus()
        app.router.push(Route.Settings(SettingsPage.Todos), Route.Todos)
    }
    Box(Modifier.fillMaxSize().background(colors.group).sky(if (room.isShort) 160.dp else 252.dp + room.top) { model.place.scrolled() }) {
        LazyColumn(
            Modifier.underBars().fillMaxSize().aboveFieldBar().swipesRows(swiping, model.place, 16.dp + maxOf(room.left, room.right)), model.place,
            PaddingValues(room.left, room.barBottom, room.right),
        ) {
            item("heading") { Heading(model) }
            val rows = model.rows(model.showsDone)
            items(rows, { it.id }, { "todo" }) { item ->
                SwipedRow(swiping, item.id, Modifier.animateItem(Motion.quick(), Motion.standard(), Motion.quick()).cardRow(item == rows.first(), item == rows.last(), 53.dp)) {
                    TodoRow(item, model) { threadId ->
                        keyboard.clearFocus()
                        app.router.push(Route.Letter(ThreadRef(threadId, messageId = item.messageId, order = listOf(threadId))), Route.Todos)
                    }
                }
            }
            if (rows.isEmpty()) item("nothing") { NoRows(model, ::openSettings) }
            item("bar") { BelowFieldBar() }
        }
        NewTodoBar(model, Modifier.align(Alignment.BottomCenter))
        val under = with(LocalDensity.current) { 32.dp.toPx() }
        val hasTitle by remember(model, under) { derivedStateOf { model.place.scrolled() > under } }
        PageBar(
            { BarTitle(str(R.string.to_dos), isShown = hasTitle || room.isShort) }, ground = colors.group, sky = colors.skyTop, scrolled = model.place::scrolled,
            trailing = { More(model, ::openSettings) },
        )
    }
}

@Composable
private fun More(model: TodosModel, openSettings: () -> Unit) {
    val menu = rememberMenu {
        if (app.aiEnabled) item(text(R.string.extract_from_recent_mail), R.drawable.ic_auto_awesome, isEnabled = !model.isScanning) { model.scan() }
        val done = model.rows(done = true)
        item(text(R.string.clear_completed), R.drawable.ic_playlist_remove, isEnabled = done.isNotEmpty()) { model.remove(done, text(R.string.cleared)) }
        line()
        item(text(R.string.extraction_settings), R.drawable.ic_tune, onClick = openSettings)
    }
    RoundButton(R.drawable.ic_more_horiz, str(R.string.more), menu.anchor, onClick = menu::open)
}

/** The large title, how much there is to do, and the choice between what is open and what is done. */
@Composable
private fun Heading(model: TodosModel) = Column(Modifier.padding(start = 16.dp, end = 16.dp, bottom = 25.dp)) {
    if (!LocalRoom.current.isShort) {
        Text(str(R.string.to_dos), Modifier.padding(start = 4.dp).semantics { heading() }, 34.sp, Bold, lines = 1)
        val count = model.openCount
        Text(plural(R.plurals.pending, count, count), Modifier.padding(start = 4.dp, top = 4.dp, bottom = 17.dp).alpha(if (model.items == null) 0f else 1f), 14.5.sp, color = colors.ink2)
    }
    Segments(listOf(str(R.string.pending_2), str(R.string.completed)), if (model.showsDone) 1 else 0) { model.showsDone = it == 1 }
}

/** What stands there instead of the rows. */
@Composable
private fun NoRows(model: TodosModel, openSettings: () -> Unit) {
    val failure = model.failure
    when {
        model.items == null -> if (failure != null) FailedLoad(str(R.string.couldnt_load_to_dos), failure) { app.scope.launch { model.refresh() } }
        model.showsDone -> BlankState(str(R.string.no_completed_to_dos_yet))
        app.aiEnabled && app.settings.autoExtractTodos -> BlankState(str(R.string.nothing_to_do), str(R.string.to_dos_in_new_mail_will))
        else -> BlankState(str(R.string.nothing_to_do), str(R.string.turn_on_automatic_extraction_and_to)) {
            WideButton(str(R.string.extraction_settings), Modifier, ButtonKind.Plain, onClick = openSettings)
        }
    }
}

@Composable
private fun NewTodoBar(model: TodosModel, modifier: Modifier) {
    val scope = rememberCoroutineScope()
    /** Adds what was typed and stays ready for the next one. */
    fun add() {
        val title = model.newTitle.text.trim().toString()
        if (title.isEmpty()) return
        model.newTitle.clearText()
        model.showsDone = false
        Haptic.tap()
        app.attempt {
            try {
                val id = model.add(title)
                val at = model.rows(done = false).indexOfFirst { it.id == id }
                // The heading is the first one.
                if (at >= 0) scope.launch { model.place.animateScrollToItem(at + 1) }
            } catch (error: Exception) {
                if (model.newTitle.text.isEmpty()) model.newTitle.setTextAndPlaceCursorAtEnd(title)
                throw error
            }
        }
    }
    FieldBar(modifier, colors.group, trailing = { if (app.aiEnabled) ScanButton(model) }) {
        Icon(R.drawable.ic_add, size = 22.dp, tint = colors.brand)
        Field(
            model.newTitle, str(R.string.add_a_to_do), Modifier.weight(1f).heightIn(min = 48.dp), keyboard = Keys.sentences(ImeAction.Done), placeholderColor = colors.ink3,
            input = TodoTitle, onAction = ::add,
        )
    }
}

/** It breathes while the AI is reading. */
@Composable
private fun ScanButton(model: TodosModel) {
    val breath = if (model.isScanning) rememberInfiniteTransition().animateFloat(1f, 0.45f, infiniteRepeatable(tween(700), RepeatMode.Reverse)) else null
    RoundButton(
        R.drawable.ic_auto_awesome, str(R.string.extract_from_recent_mail), Modifier.graphicsLayer { alpha = breath?.value ?: 1f }, 48.dp, isOn = model.isScanning, onClick = model::scan,
    )
}
