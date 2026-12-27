package app.waftmail.features.compose.keyboard

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.features.compose.ai.Polish
import app.waftmail.features.compose.message.ComposeModel
import app.waftmail.features.compose.message.ask
import app.waftmail.features.compose.page.polish
import app.waftmail.stores.app
import app.waftmail.ui.Haptic
import app.waftmail.ui.Icon
import app.waftmail.ui.Text
import app.waftmail.ui.WideButton
import app.waftmail.ui.colors
import app.waftmail.ui.str

/** What the AI can do with the text, or what it needs before it can do anything. */
@Composable
internal fun WritingPanel(model: ComposeModel) {
    if (!app.aiEnabled) return Setup(model)
    val isWide = isPanelWide
    val rows = List(3) { PanelRow(1f) }
    PanelGrid(if (isWide) 4 else 3, *(if (isWide) rows else listOf(PanelRow(if (isPanelLow) 40.dp else 48.dp)) + rows).toTypedArray()) {
        PanelCell(Modifier.columns(if (isWide) 2 else 3), corner = 24.dp, alignment = Alignment.CenterStart, onClick = {
            Haptic.tick()
            model.ask()
        }) {
            Row(Modifier.padding(horizontal = 14.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                Icon(R.drawable.ic_auto_awesome, size = 21.dp, tint = colors.brand)
                Text(str(R.string.tell_ai_what_to_write), size = 16.5.sp, color = colors.ink3, lines = 1)
            }
        }
        for (polish in Polish.entries) {
            PanelCell(str(polish.title), polish.sign, Modifier.columns(if (isWide && polish == Polish.entries.last()) 2 else 1), tint = colors.brand) {
                Haptic.tick()
                if (model.editor.isBlank) model.ask() else model.polish(polish)
            }
        }
    }
}

@Composable
private fun Setup(model: ComposeModel) = Column(
    Modifier.fillMaxSize().padding(horizontal = 24.dp), Arrangement.spacedBy(14.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
) {
    Icon(R.drawable.ic_auto_awesome, size = 30.dp, tint = colors.brand)
    Text(str(R.string.choose_an_ai_service_and_paste), size = 15.sp, color = colors.ink2, align = TextAlign.Center, isBalanced = true)
    WideButton(str(R.string.set_up), Modifier) {
        Haptic.tick()
        model.drafting.openSettings()
    }
}
