package app.waftmail.ui

import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.core.spring
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import kotlin.math.PI

/** The colours of the app; the desktop app's, with Waft's sky. */
@Immutable
class Palette(val isDark: Boolean) {
    private fun of(light: Long, dark: Long) = Color(if (isDark) dark else light)

    /** The page behind mail. */
    val paper = of(0xffffffff, 0xff121316)

    /** The page behind groups of cards (mailboxes, settings). */
    val group = of(0xfff2f4f8, 0xff0e0f12)
    val card = of(0xffffffff, 0xff1c1e24)

    /** What floats above a page: round buttons, menus. */
    val raised = of(0xffffffff, 0xff24262d)

    /** The background of a sheet, and of the cards on one. */
    val sheet = of(0xfff3f4f8, 0xff17181d)
    val sheetCard = of(0xffffffff, 0xff23252c)

    /** Text: main, secondary, supporting, placeholder. */
    val ink = of(0xff18181c, 0xffeceef2)
    val ink2 = of(0xff585963, 0xffa3a6b1)
    val ink3 = of(0xff7f808a, 0xff80838f)
    val ink4 = of(0xffb4b5be, 0xff565a66)

    val hairline = of(0x1a0f121c, 0x17ffffff)

    /** Soft fills, and the fill of something pressed. */
    val wash = of(0x0d0f121c, 0x11ffffff)
    val wash2 = of(0x170f121c, 0x1fffffff)

    val brand = of(0xff2563eb, 0xff3b82f6)
    val brandText = of(0xff1d4ed8, 0xff7cb3ff)
    val brandSoft = of(0x1a2563eb, 0x2b3b82f6)
    val amber = of(0xffd97706, 0xfff59e0b)
    val amberSoft = of(0x1fd97706, 0x26f59e0b)
    val positive = of(0xff16a34a, 0xff34d399)
    val danger = of(0xffdc2626, 0xfff87171)
    val dangerSoft = of(0x16dc2626, 0x21f87171)
    val violet = of(0xff6d4fd8, 0xffa78bfa)
    val skyTop = of(0xffcfe9ff, 0xff142c69)
    val skyBottom = of(0xffe9f5ff, 0xff131c3a)
    val breeze = of(0x332578eb, 0x338cb9ff)
    val toggleOn = of(0xff16a34a, 0xff22a06b)

    /** Under what floats, so that it stands out from the page. */
    val shade = of(0x40101a38, 0x99000000)

    fun pick(light: Long, dark: Long) = of(light, dark)
}

private val Light = Palette(false)
private val Dark = Palette(true)

val LocalPalette = staticCompositionLocalOf { Light }

/** The colour of text and symbols that say nothing of their own. */
val LocalInk = compositionLocalOf { Light.ink }

/** Cards are a little lighter on a sheet than on a page. */
val LocalOnSheet = staticCompositionLocalOf { false }

val colors: Palette
    @Composable @ReadOnlyComposable
    get() = LocalPalette.current

@Composable
fun WaftTheme(isDark: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    val palette = if (isDark) Dark else Light
    CompositionLocalProvider(LocalPalette provides palette, LocalInk provides palette.ink, content = content)
}

/** The app's movements: no bounce, except after a throw. */
object Motion {
    /** In milliseconds: the welcome page moves what the launch screen has shown at the same place only after that. */
    const val LAUNCH_SCREEN_FADES = 220L

    /** The same number for the iPhone app: how many seconds a spring takes. */
    fun <T> spring(response: Double, damping: Float = 1f, threshold: T? = null): FiniteAnimationSpec<T> {
        val pace = 2 * PI / response
        return spring(damping, (pace * pace).toFloat(), threshold)
    }

    fun <T> standard(threshold: T? = null): FiniteAnimationSpec<T> = spring(0.36, 1f, threshold)
    fun <T> quick(threshold: T? = null): FiniteAnimationSpec<T> = spring(0.26, 1f, threshold)
    fun <T> thrown(threshold: T? = null): FiniteAnimationSpec<T> = spring(0.36, 0.82f, threshold)
}

/** A colour as the mail code stores it, such as `#0D9488`. */
fun cssColor(css: String?): Color? {
    if (css == null || css.length != 7 || css[0] != '#') return null
    return css.substring(1).toLongOrNull(16)?.let { Color(it or 0xff000000) }
}
