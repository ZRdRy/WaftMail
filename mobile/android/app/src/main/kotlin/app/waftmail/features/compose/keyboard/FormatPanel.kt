package app.waftmail.features.compose.keyboard

import androidx.annotation.DrawableRes
import androidx.compose.runtime.Composable
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.features.compose.ai.Polish.Sign
import app.waftmail.features.compose.editor.Editor
import app.waftmail.features.compose.text.LineFormat
import app.waftmail.features.compose.text.LineStyle
import app.waftmail.features.compose.text.Look
import app.waftmail.ui.Bold
import app.waftmail.ui.Haptic
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.str

/** The formats of the text. Those at the caret are blue. */
@Composable
internal fun FormatPanel(editor: Editor) {
    val formats = editor.formats
    // Headings are bold anyway.
    val isHeading = formats.line.kind is LineStyle.Kind.Heading
    fun act(change: () -> Unit) {
        Haptic.tick()
        change()
    }

    @Composable
    fun Style(name: String, size: TextUnit, weight: FontWeight, format: LineFormat) {
        val isOn = format.isOn(formats.line)
        PanelCell(isOn = isOn, onClick = { act { editor.toggle(format) } }) { Text(name, size = size, weight = weight, color = if (isOn) colors.brand else colors.ink, lines = 1) }
    }

    @Composable
    fun Words(name: String, @DrawableRes icon: Int, look: Look) =
        PanelCell(name, Sign.Picture(icon), isOn = look in formats.looks && !(isHeading && look == Look.Bold), speaks = true) { act { editor.toggle(look) } }

    @Composable
    fun Block(name: String, @DrawableRes icon: Int, format: LineFormat) = PanelCell(name, Sign.Picture(icon), isOn = format.isOn(formats.line), speaks = true) { act { editor.toggle(format) } }

    PanelGrid(4, if (isPanelLow) PanelRow(1f) else PanelRow(0.74f, 50.dp), PanelRow(1f), PanelRow(1f)) {
        Style(str(R.string.title), 20.sp, Bold, LineFormat.Heading(1))
        Style(str(R.string.heading), 18.sp, Bold, LineFormat.Heading(2))
        Style(str(R.string.subheading), 16.5.sp, Semibold, LineFormat.Heading(3))
        Style(str(R.string.text_3), 16.5.sp, FontWeight.Normal, LineFormat.Body)
        Words(str(R.string.bold), R.drawable.ic_format_bold, Look.Bold)
        Words(str(R.string.italic), R.drawable.ic_format_italic, Look.Italic)
        Words(str(R.string.underline), R.drawable.ic_format_underlined, Look.Underline)
        Block(str(R.string.quote), R.drawable.ic_format_quote, LineFormat.Quote)
        Block(str(R.string.list), R.drawable.ic_format_list_bulleted, LineFormat.Bullets)
        Block(str(R.string.numbered_list), R.drawable.ic_format_list_numbered, LineFormat.Numbers)
        Block(str(R.string.code_block), R.drawable.ic_code, LineFormat.Code)
        PanelCell(str(R.string.divider), Sign.Picture(R.drawable.ic_horizontal_rule), speaks = true) { act(editor::insertRule) }
    }
}
