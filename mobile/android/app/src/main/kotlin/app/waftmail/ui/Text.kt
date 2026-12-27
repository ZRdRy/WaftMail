package app.waftmail.ui

import androidx.annotation.DrawableRes
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.PlatformTextStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp

val Medium = FontWeight.Medium
val Semibold = FontWeight.SemiBold
val Bold = FontWeight.Bold

private val NoPadding = PlatformTextStyle(includeFontPadding = false)
private val Centred = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None)

/**
 * How high a line is, by the size of its letters: small text needs more air than large. It is said for
 * every text, so that a line with Chinese in it is as high as one without.
 */
private fun lineHeight(size: Float) = when {
    size <= 17 -> 1.3f
    size >= 28 -> 1.21f
    else -> 1.3f - (size - 17) / 11 * 0.09f
}

/** [lineSpacing] is what lies between two lines beyond that. */
fun textStyle(
    size: TextUnit = 17.sp, weight: FontWeight = FontWeight.Normal, align: TextAlign = TextAlign.Unspecified, lineSpacing: Float = 0f,
    isMono: Boolean = false, hasEvenDigits: Boolean = false, isBalanced: Boolean = false, tracking: TextUnit = TextUnit.Unspecified,
    decoration: TextDecoration? = null, color: Color = Color.Unspecified,
) = TextStyle(
    color = color,
    fontSize = size,
    fontWeight = weight,
    fontFamily = if (isMono) FontFamily.Monospace else null,
    fontFeatureSettings = if (hasEvenDigits) "tnum" else null,
    letterSpacing = tracking,
    textAlign = align,
    textDecoration = decoration,
    lineHeight = (lineHeight(size.value) + lineSpacing / size.value).em,
    lineHeightStyle = Centred,
    lineBreak = if (isBalanced) LineBreak.Heading else LineBreak.Unspecified,
    platformStyle = NoPadding,
)

/** The system font at a designed size, which still grows with the reader's text size. */
@Composable
fun Text(
    text: String, modifier: Modifier = Modifier, size: TextUnit = 17.sp, weight: FontWeight = FontWeight.Normal, color: Color = LocalInk.current,
    lines: Int = Int.MAX_VALUE, minLines: Int = 1, align: TextAlign = TextAlign.Unspecified, lineSpacing: Float = 0f,
    isMono: Boolean = false, hasEvenDigits: Boolean = false, isBalanced: Boolean = false, tracking: TextUnit = TextUnit.Unspecified,
    decoration: TextDecoration? = null, autoSize: TextAutoSize? = null, overflow: TextOverflow = TextOverflow.Ellipsis,
    onLayout: ((TextLayoutResult) -> Unit)? = null,
) = BasicText(
    text, modifier, textStyle(size, weight, align, lineSpacing, isMono, hasEvenDigits, isBalanced, tracking, decoration), onLayout,
    overflow = overflow, maxLines = lines, minLines = minLines, color = { color }, autoSize = autoSize,
)

@Composable
fun Text(
    text: AnnotatedString, modifier: Modifier = Modifier, size: TextUnit = 17.sp, weight: FontWeight = FontWeight.Normal, color: Color = LocalInk.current,
    lines: Int = Int.MAX_VALUE, align: TextAlign = TextAlign.Unspecified, lineSpacing: Float = 0f, isBalanced: Boolean = false,
    inline: Map<String, InlineTextContent> = emptyMap(), overflow: TextOverflow = TextOverflow.Ellipsis, onLayout: ((TextLayoutResult) -> Unit)? = null,
) = BasicText(
    text, modifier, textStyle(size, weight, align, lineSpacing, isBalanced = isBalanced), onLayout,
    overflow = overflow, maxLines = lines, inlineContent = inline, color = { color },
)

/** A symbol of one colour. Without a [label] it only decorates what stands beside it. */
@Composable
fun Icon(@DrawableRes icon: Int, modifier: Modifier = Modifier, size: Dp = 22.dp, tint: Color = LocalInk.current, label: String? = null) =
    Image(painterResource(icon), label, modifier.size(size), colorFilter = ColorFilter.tint(tint))
