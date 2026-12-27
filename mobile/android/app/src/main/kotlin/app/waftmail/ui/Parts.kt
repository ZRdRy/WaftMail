package app.waftmail.ui

import androidx.annotation.DrawableRes
import androidx.compose.animation.core.EaseOut
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.layout.SubcomposeLayout
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.hideFromAccessibility
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.system.Clipboard
import kotlin.math.roundToInt

/** A small label under a row, outlined: a file, a count. */
@Composable
fun Chip(text: String, @DrawableRes icon: Int? = null, modifier: Modifier = Modifier) {
    Row(
        modifier.widthIn(max = 210.dp).height(27.dp).border(0.75.dp, colors.hairline, RoundedCornerShape(9.dp)).padding(horizontal = 9.dp),
        Arrangement.spacedBy(5.dp), Alignment.CenterVertically,
    ) {
        if (icon != null) Icon(icon, size = 15.dp, tint = colors.ink2)
        Text(text, size = 13.sp, color = colors.ink2, lines = 1)
    }
}

/** Filled softly with its colour: a label, a warning. [opens]: it is a button with more behind it. */
@Composable
fun TintedChip(text: String, tint: Color, modifier: Modifier = Modifier, @DrawableRes icon: Int? = null, opens: Boolean = false) {
    val color = if (colors.isDark) lerp(tint, Color.White, 0.3f) else tint
    Row(
        modifier.heightIn(min = 22.dp).background(tint.copy(alpha = 0.13f), RoundedCornerShape(7.dp)).padding(horizontal = 8.dp),
        Arrangement.spacedBy(4.dp), Alignment.CenterVertically,
    ) {
        if (icon != null) Icon(icon, size = 14.dp, tint = color)
        Text(text, size = 12.sp, weight = Medium, color = color, lines = 1)
        if (opens) Icon(R.drawable.ic_keyboard_arrow_down, Modifier.alpha(0.7f), 14.dp, color)
    }
}

/** A login code with a button that copies it. */
@Composable
fun CodeChip(code: String, onCopy: () -> Unit) {
    var isCopied by remember(code) { mutableStateOf(false) }
    Row(
        Modifier.height(30.dp).background(colors.brandSoft, RoundedCornerShape(9.dp)).padding(start = 10.dp, end = 4.dp),
        Arrangement.spacedBy(9.dp), Alignment.CenterVertically,
    ) {
        Text(groupedCode(code), size = 14.5.sp, weight = Semibold, color = colors.brandText, hasEvenDigits = true, tracking = 0.8.sp, lines = 1)
        Box(
            Modifier.pressable {
                Clipboard.putCode(code)
                Haptic.success()
                isCopied = true
                onCopy()
            }.height(23.dp).background(colors.brand, RoundedCornerShape(7.dp)).padding(horizontal = 9.dp),
            Alignment.Center,
        ) {
            Text(if (isCopied) str(R.string.copied) else str(R.string.copy), size = 12.5.sp, weight = Semibold, color = Color.White, lines = 1)
        }
    }
}

/** Six digits read more easily as two groups of three. */
fun groupedCode(code: String): String =
    if ((code.length == 6 || code.length == 8) && code.all(Char::isDigit)) "${code.take(code.length / 2)} ${code.drop(code.length / 2)}" else code

/** A line of advice above a list, or in a letter: no network, a mailbox that needs its password. */
@Composable
fun Notice(
    @DrawableRes icon: Int, text: String, modifier: Modifier = Modifier.padding(horizontal = 16.dp), isWarning: Boolean = false, button: String? = null,
    onClick: () -> Unit = {},
) {
    Row(
        modifier.fillMaxWidth()
            .background(if (isWarning) colors.amberSoft else colors.wash, RoundedCornerShape(18.dp)).padding(start = 14.dp, end = if (button == null) 14.dp else 8.dp),
        Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
    ) {
        Icon(icon, size = 20.dp, tint = if (isWarning) colors.amber else colors.ink2)
        Text(text, Modifier.weight(1f).padding(vertical = 11.dp), 14.sp, color = if (isWarning) colors.ink else colors.ink2)
        if (button != null) {
            Text(button, Modifier.pressable(onClick = onClick).padding(horizontal = 6.dp, vertical = 11.dp), 14.sp, Semibold, colors.brandText, lines = 1)
        }
    }
}

/** The small title in the bar, which appears once the large one has scrolled away. */
@Composable
fun BarTitle(title: String, detail: String? = null, isShown: Boolean = true, modifier: Modifier = Modifier) {
    val shown by animateFloatAsState(if (isShown) 1f else 0f, tween(180, easing = EaseOut))
    Column(
        modifier.graphicsLayer { alpha = shown }.then(if (isShown) Modifier else Modifier.semantics { hideFromAccessibility() }),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(title, Modifier.semantics { heading() }, weight = Semibold, lines = 1, align = TextAlign.Center)
        if (detail != null) Text(detail, size = 12.sp, color = colors.ink2, lines = 1, align = TextAlign.Center)
    }
}

/** What a page says when there is nothing on it. */
@Composable
fun BlankState(title: String, detail: String? = null, modifier: Modifier = Modifier, isSmall: Boolean = false, below: (@Composable () -> Unit)? = null) {
    Column(
        modifier.fillMaxWidth().padding(horizontal = if (isSmall) 20.dp else 40.dp).padding(top = if (isSmall) 34.dp else 84.dp, bottom = if (isSmall) 34.dp else 60.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        if (!isSmall) Envelope(Modifier.padding(bottom = 18.dp), paper = colors.pick(0xffe2edff, 0xffdfe9ff))
        Text(title, size = if (isSmall) 17.sp else 19.sp, weight = Semibold, align = TextAlign.Center)
        if (detail != null) Text(detail, Modifier.padding(top = 5.dp), 15.sp, color = colors.ink3, lineSpacing = 2f, align = TextAlign.Center, isBalanced = true)
        if (below != null) Box(Modifier.padding(top = 20.dp)) { below() }
    }
}

/** The first of [choices] that needs no more than the width there is; when none does, the last. */
@Composable
fun FirstThatFits(vararg choices: @Composable () -> Unit, modifier: Modifier = Modifier) = SubcomposeLayout(modifier) { constraints ->
    val fitting = choices.indices.firstNotNullOf { i ->
        subcompose(i, choices[i]).single().takeIf { i == choices.lastIndex || it.maxIntrinsicWidth(constraints.maxHeight) <= constraints.maxWidth }
    }.measure(constraints)
    layout(fitting.width, fitting.height) { fitting.place(0, 0) }
}

/** Where long words or large letters need more than the width there is, everything gets a little smaller. */
fun Modifier.shrinksToFit() = layout { row, constraints ->
    val width = maxOf(constraints.maxWidth, row.maxIntrinsicWidth(constraints.maxHeight))
    val scale = constraints.maxWidth / width.toFloat()
    val placed = row.measure(Constraints.fixedWidth(width))
    layout(constraints.maxWidth, (placed.height * scale).roundToInt()) {
        placed.placeWithLayer(0, 0) {
            scaleX = scale
            scaleY = scale
            transformOrigin = TransformOrigin(0f, 0f)
        }
    }
}
