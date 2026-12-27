package app.waftmail.features.compose.keyboard

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.offset
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.features.compose.message.ComposeModel
import app.waftmail.features.compose.message.insert
import app.waftmail.features.compose.message.insertDate
import app.waftmail.features.compose.message.saveAsTemplate
import app.waftmail.features.compose.page.goTo
import app.waftmail.stores.Prefs
import app.waftmail.stores.Route
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.app
import app.waftmail.ui.DateText
import app.waftmail.ui.Haptic
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.TextButton
import app.waftmail.ui.colors
import app.waftmail.ui.str

/** Texts to use again, the signature and the date. */
@Composable
internal fun InsertPanel(model: ComposeModel) {
    val templates = app.prefs.templates
    if (isPanelWide) {
        PanelGrid(2, PanelRow(1f)) {
            PanelGrid(1, PanelRow(24.dp), PanelRow(1f)) {
                Heading(model, templates.isNotEmpty())
                if (templates.isEmpty()) NoTemplates(model) else Templates(model, templates, isWide = true)
            }
            PanelGrid(1, PanelRow(1f), PanelRow(1f)) {
                SignatureCell(model)
                DateCell(model)
            }
        }
    } else {
        PanelGrid(2, PanelRow(24.dp), PanelRow(1f), PanelRow(58.dp)) {
            Heading(model, templates.isNotEmpty(), Modifier.columns(2))
            if (templates.isEmpty()) NoTemplates(model, Modifier.columns(2)) else Templates(model, templates, isWide = false, Modifier.columns(2))
            SignatureCell(model)
            DateCell(model)
        }
    }
}

@Composable
private fun Heading(model: ComposeModel, hasTemplates: Boolean, modifier: Modifier = Modifier) = Row(modifier.padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
    Text(str(R.string.templates), Modifier.weight(1f).semantics { heading() }, 14.sp, Semibold, colors.ink2, lines = 1)
    if (hasTemplates && !model.editor.isBlank) Save(model)
}

@Composable
private fun Save(model: ComposeModel) = TextButton(str(R.string.save_body_as_template), Modifier.wrapContentHeight(unbounded = true), 14.5f) {
    Haptic.tick()
    model.saveAsTemplate()
}

@Composable
private fun Templates(model: ComposeModel, templates: List<Prefs.Template>, isWide: Boolean, modifier: Modifier = Modifier) {
    val list = rememberLazyListState()
    var known by remember { mutableIntStateOf(templates.size) }
    LaunchedEffect(templates.size) {
        if (templates.size > known) list.animateScrollToItem(templates.size - 1)
        known = templates.size
    }
    // On a phone they go on to the edges of the display.
    val margin = if (isWide) 0.dp else 12.dp
    val reaching = Modifier.layout { content, constraints ->
        val more = margin.roundToPx()
        val placed = content.measure(constraints.offset(horizontal = 2 * more))
        layout(constraints.maxWidth, placed.height) { placed.place(-more, 0) }
    }
    LazyRow(modifier.then(reaching).clip(if (isWide) RoundedCornerShape(16.dp) else RectangleShape), list, PaddingValues(horizontal = margin), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        items(templates, { it.id }) { template ->
            PanelCell(Modifier.width(168.dp).fillMaxHeight(), alignment = Alignment.TopStart, onClick = {
                Haptic.tick()
                model.insert(template)
            }) { Card(template) }
        }
    }
}

@Composable
private fun Card(template: Prefs.Template) = Column(Modifier.padding(start = 14.dp, end = 14.dp, top = 13.dp, bottom = 8.dp), Arrangement.spacedBy(5.dp)) {
    Text(template.name, size = 15.5.sp, weight = Semibold, lines = 1)
    // Without its empty lines, more of the text can be seen.
    val text = remember(template.text) { template.text.split('\n').filter { it.isNotEmpty() }.joinToString("\n") }
    Text(
        text,
        Modifier.weight(1f).fillMaxWidth().graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }.drawWithContent {
            drawContent()
            drawRect(Brush.verticalGradient(0.72f to Color.Black, 1f to Color.Transparent), blendMode = BlendMode.DstIn)
        },
        13.5.sp, color = colors.ink2, lineSpacing = 1.5f,
    )
}

@Composable
private fun NoTemplates(model: ComposeModel, modifier: Modifier = Modifier) = Box(modifier.background(panelGround, RoundedCornerShape(16.dp)), Alignment.Center) {
    Column(Modifier.padding(horizontal = 20.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Text(str(R.string.save_what_you_write_often_as), size = 14.sp, color = colors.ink3, align = TextAlign.Center, isBalanced = true)
        if (!model.editor.isBlank) Save(model)
    }
}

@Composable
private fun SignatureCell(model: ComposeModel) {
    val hasOne = model.offeredSignature.isNotEmpty()
    val detail = if (!hasOne) str(R.string.none_for_this_mailbox) else if (model.isSigned) str(R.string.added) else str(R.string.not_added)
    PanelWideCell(str(R.string.signature), detail, R.drawable.ic_signature, Modifier.fillMaxSize(), isOn = model.isSigned && hasOne) {
        Haptic.tick()
        if (hasOne) model.isSigned = !model.isSigned else model.goTo(Route.Settings(SettingsPage.Writing))
    }
}

@Composable
private fun DateCell(model: ComposeModel) = PanelWideCell(str(R.string.todays_date), remember { DateText.day(System.currentTimeMillis()) }, R.drawable.ic_calendar_today, Modifier.fillMaxSize()) {
    Haptic.tick()
    model.insertDate()
}
