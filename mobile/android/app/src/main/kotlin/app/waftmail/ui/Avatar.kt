package app.waftmail.ui

import android.content.Context
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.core.graphics.createBitmap
import app.waftmail.R
import app.waftmail.core.ProviderKind
import app.waftmail.stores.SiteIcons
import kotlin.math.absoluteValue

/** The first letter of a name on one of seven colours, always the same one for an address. */
@Composable
fun Avatar(name: String, email: String, modifier: Modifier = Modifier, size: Dp = 42.dp) {
    val tone = Tones[toneOf(email.ifEmpty { name })]
    val isDark = colors.isDark
    Box(modifier.size(size).background(if (isDark) tone.darkFill else tone.fill, CircleShape).clearAndSetSemantics {}, Alignment.Center) {
        // The letter belongs to the picture, so it does not grow with the text size.
        Text(initialsOf(name.ifEmpty { email }), size = with(LocalDensity.current) { (size * 0.405f).toSp() }, weight = Semibold, color = if (isDark) tone.dark else tone.text, lines = 1)
    }
}

/** The same as a picture, for where the system draws. */
fun avatarPicture(name: String, email: String, context: Context): Bitmap {
    val tone = Tones[toneOf(email.ifEmpty { name })]
    val isDark = context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
    val side = context.resources.getDimension(android.R.dimen.notification_large_icon_width)
    val picture = createBitmap(side.toInt(), side.toInt())
    val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    Canvas(picture).run {
        paint.color = (if (isDark) tone.darkFill else tone.fill).toArgb()
        drawCircle(side / 2, side / 2, side / 2, paint)
        paint.color = (if (isDark) tone.dark else tone.text).toArgb()
        paint.textSize = side * 0.405f
        paint.textAlign = Paint.Align.CENTER
        paint.typeface = Typeface.create(Typeface.DEFAULT, 600, false)
        drawText(initialsOf(name.ifEmpty { email }), side / 2, side / 2 - (paint.ascent() + paint.descent()) / 2, paint)
    }
    return picture
}

private class Tone(fill: Long, darkFill: Long, text: Long, dark: Long) {
    val fill = Color(fill)
    val darkFill = Color(darkFill)
    val text = Color(text)
    val dark = Color(dark)
}

private val Tones = listOf(
    Tone(0xffe6f1fe, 0xff12304f, 0xff0066cc, 0xff6eb8ff),
    Tone(0xffe6f5ec, 0xff133529, 0xff15803d, 0xff5eeab0),
    Tone(0xffefe9fe, 0xff2c2550, 0xff6d28d9, 0xffc4b5fd),
    Tone(0xfffef3dc, 0xff3c2f12, 0xffb45309, 0xfffcd34d),
    Tone(0xfffce8ee, 0xff40202f, 0xffbe185d, 0xfff9a8d4),
    Tone(0xffe3f6f4, 0xff123734, 0xff0f766e, 0xff5eead4),
    Tone(0xffe8ecfd, 0xff252b55, 0xff4338ca, 0xffa5b4fc),
)

private fun toneOf(key: String): Int = (key.fold(0) { hash, letter -> hash * 31 + letter.code }.toLong().absoluteValue % 7).toInt()

/** One character, or the first letters of two words in Latin script. */
private fun initialsOf(name: String): String {
    val first = name.firstOrNull() ?: return "?"
    if (first.code > 127) return name.substring(0, name.offsetByCodePoints(0, 1))
    return name.split(' ').filter { it.isNotEmpty() }.take(2).joinToString("") { it.take(1) }.uppercase()
}

/**
 * The icon of a mail service. It fills its tile, as the icon of an app does on the home screen. A
 * mailbox on a domain of its own shows the icon of its website, if there is one.
 */
@Composable
fun ProviderIcon(provider: ProviderKind, modifier: Modifier = Modifier, email: String = "", size: Dp = 30.dp, radius: Dp = size * 0.3f) {
    val shape = RoundedCornerShape(radius)
    Box(
        // The ground is for the icons of websites that have none of their own.
        modifier.size(size).clip(shape).background(colors.pick(0xffffffff, 0xffeef1f6)).border(0.5.dp, colors.hairline, shape),
        Alignment.Center,
    ) {
        val site = if (provider == ProviderKind.CustomImap) SiteIcons.of(email) else null
        val picture = provider.picture
        when {
            site != null -> Image(site.image, null, Modifier.fillMaxSize().padding(if (site.isSquare) 0.dp else size * 0.13f), contentScale = ContentScale.Fit)
            picture != null -> Image(painterResource(picture), null, Modifier.fillMaxSize())
            else -> Box(Modifier.fillMaxSize().background(Brush.verticalGradient(EnvelopeGround)), Alignment.Center) {
                Icon(R.drawable.ic_mail_fill, size = size * 0.52f, tint = Color.White)
            }
        }
    }
}

private val EnvelopeGround = listOf(Color(0xff8b99b1), Color(0xff6c7b96))

/** Its own icon. A mailbox of no known service has none. */
val ProviderKind.picture: Int?
    get() = when (this) {
        ProviderKind.Gmail -> R.drawable.provider_gmail
        ProviderKind.Outlook -> R.drawable.provider_outlook
        ProviderKind.Icloud -> R.drawable.provider_icloud
        ProviderKind.Qq -> R.drawable.provider_qq
        ProviderKind.Netease163 -> R.drawable.provider_netease163
        ProviderKind.Netease126 -> R.drawable.provider_netease126
        ProviderKind.Fastmail -> R.drawable.provider_fastmail
        ProviderKind.Yahoo -> R.drawable.provider_yahoo
        ProviderKind.Zoho -> R.drawable.provider_zoho
        ProviderKind.ExmailQq -> R.drawable.provider_exmail
        ProviderKind.AliyunQiye -> R.drawable.provider_aliyun
        ProviderKind.Feishu -> R.drawable.provider_feishu
        ProviderKind.CustomImap, ProviderKind.Demo -> null
    }
