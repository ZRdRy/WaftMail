package app.waftmail.features.reader

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import app.waftmail.R
import app.waftmail.ui.Medium
import app.waftmail.ui.OpeningEnvelope
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.rememberOpenness
import app.waftmail.ui.str

/** The place of the reader while no mail is open. The envelope opens as far as the display does. */
@Composable
fun NothingOpen() {
    val openness by rememberOpenness()
    Column(Modifier.fillMaxSize().background(colors.paper), Arrangement.spacedBy(6.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
        OpeningEnvelope({ openness })
        Text(str(R.string.select_a_message_to_read_it), weight = Medium, color = colors.ink3)
    }
}
