package app.waftmail.features.settings

import android.app.LocaleManager
import android.content.Intent
import android.os.Build
import android.os.LocaleList
import android.provider.Settings
import androidx.annotation.RequiresApi
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.stores.Prefs
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.app
import app.waftmail.system.SystemSettings
import app.waftmail.ui.Cell
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellPage
import app.waftmail.ui.CellValue
import app.waftmail.ui.Haptic
import app.waftmail.ui.Icon
import app.waftmail.ui.Motion
import app.waftmail.ui.Text
import app.waftmail.ui.TileIcon
import app.waftmail.ui.ToggleCell
import app.waftmail.ui.Unfolding
import app.waftmail.ui.colors
import app.waftmail.ui.pressable
import app.waftmail.ui.str
import java.util.Locale

/** How the app looks, and what happens to a message once it has been dealt with. */
@Composable
fun GeneralSettings() {
    val settings = app.settings
    val prefs = app.prefs
    CellPage(str(R.string.general), beside = { AfterReading() }) {
        CellGroup(str(R.string.appearance)) {
            PictureChoice(listOf("system" to str(R.string.match_system), "light" to str(R.string.light), "dark" to str(R.string.dark)), settings.theme, { theme -> app.updateSettings { it.copy(theme = theme) } }) { PhonePicture(it) }
        }
        CellGroup(str(R.string.list)) {
            PictureChoice(listOf("card" to str(R.string.comfortable), "list" to str(R.string.compact)), settings.listDensity, { density -> app.updateSettings { it.copy(listDensity = density) } }) { ListPicture(it) }
            // A compact row has room for one line only.
            Unfolding(settings.listDensity != "list") {
                ChoiceCell(str(R.string.message_preview), listOf(0 to str(R.string.not_shown), 1 to str(R.string.text_1_line), 2 to str(R.string.text_2_lines)), prefs.previewLines) { prefs.previewLines = it }
            }
        }
        CellGroup { if (Build.VERSION.SDK_INT >= 33) LanguageChoice() else SystemLanguage() }
    }
}

@Composable
private fun AfterReading() {
    val settings = app.settings
    val prefs = app.prefs
    CellGroup(str(R.string.after_reading_a_message)) {
        ToggleCell(str(R.string.mark_messages_as_read_when_opened), isOn = settings.markReadOnOpen) { on -> app.updateSettings { it.copy(markReadOnOpen = on) } }
        ChoiceCell(str(R.string.after_archiving_or_deleting), listOf(Prefs.AfterDone.List to str(R.string.back_to_list), Prefs.AfterDone.Next to str(R.string.next_message_2)), prefs.afterDone) { prefs.afterDone = it }
        ToggleCell(str(R.string.archive_after_replying), str(R.string.moves_the_message_out_of_the), settings.archiveAfterReply) { on -> app.updateSettings { it.copy(archiveAfterReply = on) } }
        ToggleCell(str(R.string.confirm_before_moving_to_trash), str(R.string.when_off_it_moves_right_away), settings.confirmBeforeTrash) { on -> app.updateSettings { it.copy(confirmBeforeTrash = on) } }
    }
    CellGroup { PageCell(str(R.string.keyboard_shortcuts), SettingsPage.Shortcuts, icon = { TileIcon(R.drawable.ic_keyboard, TileColor.Grey) }) }
}

/** The system keeps the language of each app; it is the one its own settings show. */
@RequiresApi(33)
@Composable
private fun LanguageChoice() {
    val manager = app.context.getSystemService(LocaleManager::class.java)
    val chosen = manager.applicationLocales.let { if (it.isEmpty) "" else interfaceLanguage(it[0]) }
    val names = LanguageNames.interfaces.map { it to LanguageNames.of(it) }
    ChoiceCell(str(R.string.interface_language), listOf("" to str(R.string.match_system)) + names, chosen, LanguageNames.of(str(R.string.language))) {
        manager.applicationLocales = LocaleList.forLanguageTags(it)
    }
}

private fun interfaceLanguage(locale: Locale): String =
    if (locale.language != "zh") locale.language else if (locale.script == "Hant" || locale.country in listOf("TW", "HK", "MO")) "zh-Hant" else "zh-Hans"

/** Before Android 13 there is one language for all apps. */
@Composable
private fun SystemLanguage() = Cell(str(R.string.interface_language), onClick = { SystemSettings.open(Intent(Settings.ACTION_LOCALE_SETTINGS)) }) { CellValue(LanguageNames.of(str(R.string.language))) }

/** Pictures side by side, each with its name and a mark below; one of them is chosen. */
@Composable
private fun PictureChoice(options: List<Pair<String, String>>, chosen: String, onChoose: (String) -> Unit, picture: @Composable (String) -> Unit) {
    Row(Modifier.fillMaxWidth().padding(start = 12.dp, end = 12.dp, top = 16.dp, bottom = 14.dp)) {
        for ((option, name) in options) {
            val isOn = option == chosen
            Column(
                Modifier.weight(1f).pressable(scale = 0.97f, role = Role.RadioButton) {
                    if (!isOn) Haptic.tick()
                    onChoose(option)
                }.semantics { selected = isOn },
                Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally,
            ) {
                picture(option)
                Text(name, size = 14.5.sp, align = TextAlign.Center)
                ChoiceMark(isOn)
            }
        }
    }
}

@Composable
private fun ChoiceMark(isOn: Boolean) {
    val on by animateFloatAsState(if (isOn) 1f else 0f, Motion.quick())
    Box(Modifier.size(22.dp), Alignment.Center) {
        Box(Modifier.size(22.dp).graphicsLayer { alpha = 1 - on }.border(1.6.dp, colors.ink4, CircleShape))
        Box(
            Modifier.size(22.dp).graphicsLayer {
                alpha = on
                scaleX = 0.6f + 0.4f * on
                scaleY = 0.6f + 0.4f * on
            }.background(colors.brand, CircleShape),
            Alignment.Center,
        ) { Icon(R.drawable.ic_check, size = 15.dp, tint = Color.White) }
    }
}

private val PictureShape = RoundedCornerShape(17.dp)

/** A small phone, light, dark, or half of each. */
@Composable
private fun PhonePicture(theme: String) {
    val half = remember { Path() }
    Canvas(Modifier.size(74.dp, 112.dp).clip(PictureShape).border(1.dp, colors.hairline, PictureShape)) {
        phone(theme == "dark")
        if (theme != "system") return@Canvas
        // The right half, cut along a slanted line.
        val lean = size.height / 2 * 0.466f
        half.rewind()
        half.moveTo(size.width / 2 + lean, 0f)
        half.lineTo(size.width, 0f)
        half.lineTo(size.width, size.height)
        half.lineTo(size.width / 2 - lean, size.height)
        half.close()
        clipPath(half) { phone(true) }
    }
}

private fun DrawScope.phone(isDark: Boolean) {
    drawRect(Color(if (isDark) 0xff16181d else 0xffffffff))
    val line = Color(if (isDark) 0xff2b2f39 else 0xffe8edf5)
    bar(Color(0xff2563eb), 9.dp, 26.dp, 34.dp, 13.dp, 5.dp)
    bar(line, 9.dp, 45.dp, 56.dp, 13.dp, 5.dp)
    bar(line, 9.dp, 64.dp, 56.dp, 13.dp, 5.dp)
}

/** Rows with a face and a preview, or one line each. */
@Composable
private fun ListPicture(density: String) {
    val name = colors.ink4
    val line = colors.wash2
    Canvas(Modifier.size(112.dp, 84.dp).border(1.dp, colors.hairline, PictureShape)) {
        if (density == "card") {
            for (row in 0..2) {
                val y = 12.dp + 23.5.dp * row
                drawCircle(Color(0xff9cc4ff), 6.5.dp.toPx(), Offset(18.5.dp.toPx(), (y + 6.5.dp).toPx()))
                bar(name, 31.dp, y, 41.dp, 4.5.dp)
                bar(line, 31.dp, y + 7.5.dp, 69.dp, 4.5.dp)
            }
        } else {
            for (row in 0..4) bar(line, 12.dp, 12.dp + 13.875.dp * row, 88.dp, 4.5.dp)
        }
    }
}

private fun DrawScope.bar(color: Color, x: Dp, y: Dp, width: Dp, height: Dp, corner: Dp = 2.dp) =
    drawRoundRect(color, Offset(x.toPx(), y.toPx()), Size(width.toPx(), height.toPx()), CornerRadius(corner.toPx()))
