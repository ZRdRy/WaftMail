package app.waftmail.features.search

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.movableContentOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.features.mailbox.name
import app.waftmail.stores.Route
import app.waftmail.stores.ThreadRef
import app.waftmail.stores.app
import app.waftmail.stores.continueWriting
import app.waftmail.ui.BarIcon
import app.waftmail.ui.Field
import app.waftmail.ui.Icon
import app.waftmail.ui.Keys
import app.waftmail.ui.LocalDeck
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.Medium
import app.waftmail.ui.PageBar
import app.waftmail.ui.RequestSoon
import app.waftmail.ui.RoundButton
import app.waftmail.ui.Segments
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.floating
import app.waftmail.ui.pressable
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.scrolled
import app.waftmail.ui.str
import app.waftmail.ui.swipesRows
import app.waftmail.ui.textStyle
import app.waftmail.ui.underBars

/**
 * Search: a page with its field above the keyboard. It finds mail, people and attachments, and also the
 * app's own pages, settings and actions. With words to start from, the results come first and the
 * keyboard stays away.
 */
@Composable
fun SearchPage(query: String) {
    val route = Route.Search(query)
    val model = remember(query) { app.router.memory(route) { SearchModel(query) } }
    val swiping = remember(model) { removing(model) }
    val room = LocalRoom.current
    val keyboard = LocalFocusManager.current
    val focus = remember { FocusRequester() }
    val beginsTyping = remember(model) { model.question.isEmpty }
    var retries by remember { mutableIntStateOf(0) }
    LaunchedEffect(model) { model.listen() }
    LaunchedEffect(model) { model.loadFrequent() }
    LaunchedEffect(model, model.question, app.mailRevision, retries) { model.look() }
    focus.RequestSoon(0, beginsTyping)
    model.place.HidesKeyboard()
    val deeds = remember(model) {
        SearchDeeds(
            run = { command ->
                keyboard.clearFocus()
                command.run(route)
            },
            open = { hit ->
                keyboard.clearFocus()
                model.remember()
                if (hit.isDraft) {
                    app.continueWriting(hit.messageId)
                } else {
                    val order = model.answer?.mail.orEmpty().filterNot { it.isDraft }.map { it.threadId }
                    app.router.push(Route.Letter(ThreadRef(hit.threadId, hit.isSpam, hit.messageId, order)), route)
                }
            },
            // The mail a file came with.
            openFile = { file ->
                keyboard.clearFocus()
                model.remember()
                app.router.push(Route.Letter(ThreadRef(file.threadId, file.isSpam, file.messageId)), route)
            },
        )
    }
    val hits = remember(model) {
        movableContentOf { modifier: Modifier, top: Dp ->
            LazyColumn(modifier.underBars().fillMaxSize().swipesRows(swiping, model.place), model.place, LocalRoom.current.let { PaddingValues(it.left, top, it.right) }) {
                val answer = model.answer
                val failure = model.failure
                when {
                    model.question.isEmpty || answer == null && failure == null -> searchStart(model, swiping)
                    answer != null -> searchResults(model, answer, deeds)
                    failure != null -> item("failure") { FailedLoad(str(R.string.couldnt_search), failure) { retries += 1 } }
                }
                item("bar") { BelowFieldBar() }
            }
        }
    }
    val screen = LocalDeck.current?.screen?.takeIf { WindowInsets.isImeVisible }
    screen?.Take { Box(Modifier.fillMaxSize().background(colors.paper)) { hits(Modifier, LocalRoom.current.top + 8.dp) } }
    Box(Modifier.fillMaxSize().background(colors.paper)) {
        val hasScope = app.accounts.size > 1
        if (screen == null) hits(Modifier.aboveFieldBar(), if (hasScope) room.barBottom else room.top + 8.dp)
        SearchBar(model, focus, Modifier.align(Alignment.BottomCenter)) {
            keyboard.clearFocus()
            app.router.close(route)
        }
        PageBar({ if (hasScope) ScopeChoice(model) }, scrolled = model.place::scrolled, leading = {})
    }
}

@Composable
private fun SearchBar(model: SearchModel, focus: FocusRequester, modifier: Modifier, onClose: () -> Unit) {
    val keyboard = LocalFocusManager.current
    val prompt = str(R.string.search_mail_contacts_files)
    FieldBar(modifier, trailing = { RoundButton(R.drawable.ic_close, str(R.string.close_search), size = 48.dp, onClick = onClose) }) {
        Icon(R.drawable.ic_search, size = 22.dp)
        if (model.filters.isNotEmpty()) FilterTokens(model)
        // Deleting in the empty field takes away the last filter before it.
        val erasing = Modifier.onPreviewKeyEvent { event ->
            val erases = event.key == Key.Backspace && event.type == KeyEventType.KeyDown && model.field.text.isEmpty() && model.filters.isNotEmpty()
            if (erases) model.filters = model.filters.dropLast(1)
            erases
        }
        Field(
            model.field, if (model.filters.isEmpty()) prompt else "", Modifier.weight(1f).then(erasing).heightIn(min = 48.dp), keyboard = Keys.plain(ImeAction.Search),
            focus = focus, label = prompt, placeholderColor = colors.ink3,
        ) {
            model.remember()
            keyboard.clearFocus()
        }
        if (model.field.text.isNotEmpty() || model.filters.isNotEmpty()) {
            BarIcon(R.drawable.ic_cancel_fill, str(R.string.clear_2), Modifier.offset(x = 6.dp), 30.dp, iconSize = 20.dp, tint = colors.ink4) {
                model.clear()
                focus.requestFocus()
            }
        }
    }
}

/** The filters that are on; tapping one takes it away. Many of them scroll, so that there is always room to type. */
@Composable
private fun FilterTokens(model: SearchModel) {
    val scroll = rememberScrollState()
    LaunchedEffect(model.filters) { scroll.scrollTo(Int.MAX_VALUE) }
    val leavingRoom = Modifier.layout { row, constraints ->
        val placed = row.measure(constraints.copy(maxWidth = maxOf(0, constraints.maxWidth - 110.dp.roundToPx())))
        layout(placed.width, placed.height) { placed.place(0, 0) }
    }
    Row(leavingRoom.clip(CircleShape).horizontalScroll(scroll), Arrangement.spacedBy(6.dp)) {
        for (filter in model.filters) {
            Box(
                Modifier.pressable(label = str(R.string.removes_this_filter), corner = 14.dp) { model.filters -= filter }.background(colors.brand, CircleShape).heightIn(min = 28.dp)
                    .padding(horizontal = 11.dp),
                Alignment.Center,
            ) { Text(str(filter.title), size = 14.sp, weight = Medium, color = Color.White, lines = 1) }
        }
    }
}

/** The mailbox to look in, above the results: side by side for as long as the names fit, else in a menu. */
@Composable
private fun ScopeChoice(model: SearchModel) {
    val everywhere = str(R.string.all_accounts)
    val ids = listOf(null) + app.accounts.map { it.id }
    val names = listOf(everywhere) + app.accounts.map(app::name)
    val at = maxOf(0, ids.indexOf(model.scope))
    val room = LocalRoom.current
    val measurer = rememberTextMeasurer()
    val label = str(R.string.account_to_search)
    val width = with(LocalDensity.current) { (room.width - room.left - room.right - 40.dp).toPx() / names.size - 12.dp.toPx() }
    val fits = remember(names, width) { names.size <= 4 && names.all { measurer.measure(it, textStyle(14.5.sp, Semibold)).size.width <= width } }
    if (fits) {
        Segments(names, at, Modifier.padding(horizontal = 4.dp).fillMaxWidth().semantics { paneTitle = label }) { model.scope = ids[it] }
        return
    }
    val menu = rememberMenu {
        ids.forEachIndexed { index, id -> item(names[index], isChecked = index == at) { model.scope = id } }
    }
    Box(Modifier.padding(horizontal = 4.dp).fillMaxWidth()) {
        Row(
            menu.anchor.pressable(scale = 0.96f, label = label, corner = 19.dp, onClick = menu::open).floating(CircleShape).heightIn(min = 38.dp).padding(horizontal = 16.dp),
            Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
        ) {
            Text(names[at], size = 15.sp, weight = Semibold, lines = 1)
            Icon(R.drawable.ic_unfold_more, size = 16.dp, tint = colors.ink3)
        }
    }
}
