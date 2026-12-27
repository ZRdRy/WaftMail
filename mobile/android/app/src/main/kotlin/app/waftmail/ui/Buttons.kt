package app.waftmail.ui

import androidx.annotation.DrawableRes
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

enum class ButtonKind { Prominent, Soft, Plain, Destructive, DestructiveSoft }

/** The wide button at the end of a sheet or a page. [isBusy]: what it started is still going on. */
@Composable
fun WideButton(
    title: String, modifier: Modifier = Modifier.fillMaxWidth(), kind: ButtonKind = ButtonKind.Prominent, @DrawableRes icon: Int? = null,
    isEnabled: Boolean = true, isBusy: Boolean = false, height: Dp = 50.dp, onClick: () -> Unit,
) {
    val color = when (kind) {
        ButtonKind.Prominent, ButtonKind.Destructive -> Color.White
        ButtonKind.Soft -> colors.ink
        ButtonKind.Plain -> colors.brandText
        ButtonKind.DestructiveSoft -> colors.danger
    }
    val ground = when (kind) {
        ButtonKind.Prominent -> colors.brand
        ButtonKind.Soft -> colors.wash2
        ButtonKind.Plain -> Color.Transparent
        ButtonKind.Destructive -> colors.danger
        ButtonKind.DestructiveSoft -> colors.dangerSoft
    }
    Row(
        modifier.alpha(if (isEnabled) 1f else 0.4f).pressable(isEnabled && !isBusy, 0.975f, corner = 25.dp, onClick = onClick)
            .background(ground, CircleShape).heightIn(min = height).padding(horizontal = 22.dp, vertical = 8.dp),
        Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), Alignment.CenterVertically,
    ) {
        if (isBusy) Spinner(18.dp, color) else if (icon != null) Icon(icon, size = 20.dp, tint = color)
        Text(title, weight = Semibold, color = color, align = TextAlign.Center)
    }
}

/** What floats above a page: the round buttons, the bars, the menus. */
@Composable
fun Modifier.floating(shape: Shape, color: Color = colors.raised, elevation: Dp = 9.dp): Modifier =
    shadow(elevation, shape, clip = false, ambientColor = colors.shade, spotColor = colors.shade)
        .clip(shape).background(color).border(0.5.dp, colors.hairline, shape)

/** A round button with one icon, as in the bars at the top. [isOn]: what it switches is on. */
@Composable
fun RoundButton(
    @DrawableRes icon: Int, label: String, modifier: Modifier = Modifier, size: Dp = 44.dp, isProminent: Boolean = false, isOn: Boolean = false,
    isEnabled: Boolean = true, onLongClick: (() -> Unit)? = null, onClick: () -> Unit,
) {
    Box(
        modifier.pressable(isEnabled, 0.9f, corner = size / 2, onLongClick = onLongClick, onClick = onClick)
            .floating(CircleShape, if (isProminent) colors.brand else colors.raised).size(size)
            .semantics {
                contentDescription = label
                if (isOn) selected = true
            },
        Alignment.Center,
    ) {
        Icon(icon, size = size * 0.5f, tint = iconTint(isProminent, isOn, isEnabled))
    }
}

/** Several buttons that share one shape. Its children are [BarIcon]s. */
@Composable
fun ButtonGroup(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    Row(modifier.floating(CircleShape), verticalAlignment = Alignment.CenterVertically) { content() }
}

/** A button in a group or a bar, without a shape of its own. */
@Composable
fun BarIcon(
    @DrawableRes icon: Int, label: String, modifier: Modifier = Modifier, width: Dp = 46.dp, height: Dp = 44.dp, iconSize: Dp = 22.dp,
    tint: Color? = null, isOn: Boolean = false, isEnabled: Boolean = true, onLongClick: (() -> Unit)? = null, onClick: () -> Unit,
) {
    Box(
        modifier.pressable(isEnabled, 0.86f, corner = height / 2, standsFree = false, onLongClick = onLongClick, onClick = onClick).size(width, height)
            .semantics {
                contentDescription = label
                if (isOn) selected = true
            },
        Alignment.Center,
    ) {
        Icon(icon, size = iconSize, tint = if (tint != null && isEnabled) tint else iconTint(false, isOn, isEnabled))
    }
}

@Composable
private fun iconTint(isProminent: Boolean, isOn: Boolean, isEnabled: Boolean) = when {
    isProminent -> Color.White
    !isEnabled -> colors.ink4
    isOn -> colors.brand
    else -> colors.ink
}

/** A few words that are a button, in the colour of the brand. */
@Composable
fun TextButton(
    title: String, modifier: Modifier = Modifier, size: Float = 14f, weight: FontWeight = Medium, isEnabled: Boolean = true, label: String = title, onClick: () -> Unit,
) {
    Text(
        title,
        modifier.pressable(isEnabled, 0.94f, corner = 8.dp, onClick = onClick).padding(horizontal = 6.dp, vertical = 8.dp).semantics { contentDescription = label },
        size.sp, weight, if (isEnabled) colors.brandText else colors.ink4, lines = 1,
    )
}
