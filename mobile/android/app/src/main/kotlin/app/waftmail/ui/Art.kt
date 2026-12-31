package app.waftmail.ui

import android.animation.ValueAnimator
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.CacheDrawScope
import androidx.compose.ui.draw.DrawResult
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathMeasure
import androidx.compose.ui.graphics.PathOperation
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.waftmail.R
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin

/** The icon of the app: of what it is drawn with, launchers show the middle. */
@Composable
fun Logo(size: Dp, modifier: Modifier = Modifier) {
    Box(modifier.size(size).clip(RoundedCornerShape(size * 0.225f)).background(Brush.verticalGradient(listOf(Color(0xff02b3fc), Color(0xff0030e8)))), Alignment.Center) {
        Image(painterResource(R.drawable.launcher_foreground), null, Modifier.requiredSize(size * 1.5f))
    }
}

/**
 * Waft's sky with a few strokes of wind, behind the large titles. [height]: how far below the top of
 * the page the blue has faded out, unless that is to be further up, at [end] in pixels. [wind]: where
 * the space of the strokes begins. It scrolls with the page, and there is more of it above for a page
 * that is pulled down.
 */
@Composable
fun Modifier.sky(height: Dp, wind: Dp = height - 352.dp, end: () -> Float = { Float.MAX_VALUE }, scrolled: () -> Float): Modifier {
    val palette = colors
    return drawWithCache { sky(palette, minOf(height.toPx(), end()), wind.toPx(), scrolled) }
}

private const val ABOVE = 420

private fun CacheDrawScope.sky(palette: Palette, height: Float, lift: Float, scrolled: () -> Float): DrawResult {
    val above = ABOVE.dp.toPx()
    val blue = Brush.verticalGradient(
        0.58f to palette.skyTop, 0.82f to palette.skyBottom, 1f to palette.skyBottom.copy(alpha = 0f), startY = -above, endY = height,
    )
    val wind = breeze(size.width / 402, density)
    val stroke = Stroke(1.4.dp.toPx(), cap = StrokeCap.Round)
    return onDrawBehind {
        val offset = scrolled()
        if (offset > height) return@onDrawBehind
        translate(top = -offset) {
            drawRect(blue, Offset(0f, -above), Size(size.width, above + height))
            translate(top = lift) { drawPath(wind, palette.breeze, style = stroke) }
        }
    }
}

/** The strokes of wind, drawn in a space of 402 × 210. */
fun breeze(x: Float, y: Float) = Path().apply {
    fun curve(x1: Int, y1: Int, x2: Int, y2: Int, x3: Int, y3: Int) = cubicTo(x1 * x, y1 * y, x2 * x, y2 * y, x3 * x, y3 * y)
    moveTo(214 * x, 66 * y)
    curve(258, 50, 306, 52, 342, 64)
    curve(378, 76, 394, 70, 412, 60)
    moveTo(262 * x, 92 * y)
    curve(300, 82, 332, 84, 360, 92)
    curve(388, 100, 398, 96, 412, 90)
    moveTo(-10 * x, 26 * y)
    curve(30, 13, 64, 17, 94, 27)
    moveTo(300 * x, 34 * y)
    curve(322, 26, 344, 26, 362, 31)
}

enum class Drift { Still, Floating, Hurrying }

/** The envelope of Waft's icon, drifting on a gust. */
@Composable
fun Envelope(
    modifier: Modifier = Modifier, width: Dp = 104.dp, drift: Drift = Drift.Still, paper: Color = Color.White, wind: Color = Color(0xff7dbbff),
    shade: Color = Color(0x3d1e50be), isPaused: Boolean = false,
) {
    // Time that passes only while there are frames: when the app was too busy to draw, it goes on from where it was.
    var time by remember { mutableFloatStateOf(0f) }
    val moves = drift != Drift.Still && !isPaused && ValueAnimator.areAnimatorsEnabled()
    if (moves) {
        LaunchedEffect(Unit) {
            var last = 0L
            while (true) withFrameNanos { now ->
                if (last != 0L) time += min((now - last) / 1e9f, 0.05f)
                last = now
            }
        }
    }
    Canvas(modifier.size(width, width * 83 / 104)) {
        if (drift == Drift.Still) return@Canvas envelope(paper, wind, shade, 1f)
        val period = if (drift == Drift.Floating) 3.6f else 0.9f
        val phase = time % period / period
        val lift = (1 - cos(phase * 2 * PI.toFloat())) / 2
        val unit = size.width / 104
        withTransform({
            translate(5 * lift * unit, -5 * lift * unit)
            rotate(-2 + 5 * lift)
        }) { envelope(paper, wind, shade, if (drift == Drift.Hurrying) phase else 1f) }
    }
}

/** [gust]: how much of the wind has blown by; it is all there at 1. */
fun DrawScope.envelope(paper: Color, wind: Color, shade: Color, gust: Float) {
    withTransform({ scale(size.width / 120, size.height / 96, Offset.Zero) }) {
        softly(EnvelopePaths.paper, shade, 7f, 8f)
        drawPath(EnvelopePaths.paper, paper)
        drawPath(EnvelopePaths.fold, Line, style = Stroke(5f, cap = StrokeCap.Round, join = StrokeJoin.Round))
        val from = if (gust < 1) max(0f, gust * 1.6f - 0.6f) else 0f
        val to = if (gust < 1) min(1f, gust * 1.6f) else 1f
        for (part in EnvelopePaths.wind) drawPath(part.trimmed(from, to), wind, style = Stroke(3f, cap = StrokeCap.Round))
    }
}

private val Line = Color(0xff2f8dfb)

/** A soft shadow below a shape: a few faint ones on top of each other, which costs no blur. */
private fun DrawScope.softly(path: Path, color: Color, radius: Float, down: Float) {
    val steps = 5
    for (step in 1..steps) {
        val width = radius * 2 * step / steps
        translate(top = down) {
            drawPath(path, color.copy(alpha = color.alpha / steps * 0.7f), style = Stroke(width, join = StrokeJoin.Round))
            if (step == 1) drawPath(path, color.copy(alpha = color.alpha * 0.7f))
        }
    }
}

private fun Path.trimmed(from: Float, to: Float): Path {
    if (from <= 0 && to >= 1) return this
    val measure = PathMeasure().also { it.setPath(this, false) }
    return Path().also { measure.getSegment(measure.length * from, measure.length * to, it, true) }
}

/** The envelope again, as far open as a display that folds is: 0 shut, 1 with its letter looking out. */
@Composable
fun OpeningEnvelope(openness: () -> Float, modifier: Modifier = Modifier, width: Dp = 150.dp) {
    val isDark = colors.isDark
    Canvas(modifier.size(width, width * 124 / 140)) {
        // In the space of the other envelope, with room around it for the flap and the shadow.
        val unit = size.width / 140
        withTransform({
            scale(unit, unit, Offset.Zero)
            translate(10f, 14f)
        }) { opening(openness().coerceIn(0f, 1f), isDark) }
    }
}

private fun DrawScope.opening(openness: Float, isDark: Boolean) {
    val paper = Color(if (isDark) 0xffdfe9ff else 0xffe2edff)
    val inside = Color(if (isDark) 0xffa6c1ef else 0xffb9d2fa)
    val seam = Color(if (isDark) 0xffaec8f1 else 0xffbcd4f9)
    val shade = Color(0x381e50be)
    // Wide open where the display is a book, and only a little more when it is flat.
    val turned = 165 * sin(openness * PI.toFloat() / 2)
    val down = cos(turned * PI.toFloat() / 180)
    val shut = EnvelopePaths.flap(down)
    fun flap(color: Color) {
        // Its line begins at the corners while it is shut, and behind the paper once it is up.
        val hidden = 0.04f * min(1f, 1 - down)
        drawPath(shut, color)
        drawPath(shut.trimmed(hidden, 1 - hidden), Line, style = Stroke(5f, cap = StrokeCap.Round, join = StrokeJoin.Round))
    }

    if (down < 0) flap(inside)
    softly(EnvelopePaths.paper, shade, 7f, 8f)
    drawPath(EnvelopePaths.paper, lerp(paper, inside, min(1f, openness * 4)))

    withTransform({
        translate(60f, 30 - 27 * openness)
        rotate(-7.85f, Offset.Zero)
    }) {
        val letter = Path().apply { addRoundRect(RoundRect(Rect(-30f, 0f, 30f, 36 + 27 * openness), CornerRadius(5f))) }
        softly(letter, shade, 2.5f, 1f)
        drawPath(letter, Color.White)
        for ((y, length) in Lines) drawRoundRect(seam, Offset(-21.5f, y), Size(length, 3.6f), CornerRadius(1.8f))
    }

    drawPath(EnvelopePaths.front, paper)
    if (down >= 0) flap(paper)
    for (part in EnvelopePaths.wind) drawPath(part, Color(0xff7dbbff), style = Stroke(3f, cap = StrokeCap.Round))
}

private val Lines = listOf(9f to 22f, 17f to 43f, 25f to 35f)

/** Its parts, in a space of 120 × 96. */
private object EnvelopePaths {
    val paper = Path().apply {
        moveTo(18f, 31f)
        cubicTo(19f, 24f, 23f, 20f, 30f, 19f)
        lineTo(88f, 11f)
        cubicTo(96f, 10f, 102f, 15f, 102f, 23f)
        lineTo(101f, 61f)
        cubicTo(101f, 68f, 96f, 73f, 89f, 74f)
        lineTo(29f, 81f)
        cubicTo(22f, 82f, 16f, 77f, 16f, 70f)
        close()
    }

    val fold = flap(1f)

    val wind = listOf(
        Path().apply {
            moveTo(16f, 88f)
            cubicTo(29f, 93f, 41f, 91f, 54f, 84f)
        },
        Path().apply {
            moveTo(4f, 44f)
            lineTo(13f, 44f)
        },
        Path().apply {
            moveTo(0f, 58f)
            lineTo(13f, 58f)
        },
    )

    /** What the letter is behind: the paper below the edges of the shut flap. */
    val front = Path().apply {
        val below = flap(1f).apply {
            for ((x, y) in listOf(130f to 19f, 130f to 96f, -10f to 96f, -10f to 28f)) lineTo(x, y)
            close()
        }
        op(below, paper, PathOperation.Intersect)
    }

    /** How far the flap reaches down: 1 shut, 0 straight at the reader, -1 all the way up. */
    fun flap(down: Float) = Path().apply {
        // Its tip turns around the line between the shoulders.
        fun y(x: Float, y: Float): Float {
            val edge = 28 - (x - 19) * 9 / 82
            return edge + (y - edge) * down
        }
        moveTo(19f, 28f)
        lineTo(53f, y(53f, 51f))
        cubicTo(58f, y(58f, 55f), 63f, y(63f, 54f), 67f, y(67f, 50f))
        lineTo(101f, 19f)
    }
}
