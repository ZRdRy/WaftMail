package app.waftmail.shell

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.CoreText
import app.waftmail.core.StartupIssue
import app.waftmail.ui.Envelope
import app.waftmail.ui.Selectable
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.str

/** The mail on this phone cannot be opened. */
@Composable
fun OpeningFailure(issue: StartupIssue) = Column(
    Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 32.dp, vertical = 48.dp), Arrangement.Center, Alignment.CenterHorizontally,
) {
    Envelope(Modifier.padding(bottom = 22.dp), paper = colors.pick(0xffe2edff, 0xffdfe9ff))
    Text(str(R.string.cant_open_the_mail_on_this), size = 20.sp, weight = Semibold, align = TextAlign.Center)
    Text(
        str(R.string.your_mail_is_still_here_and), Modifier.widthIn(max = 420.dp).padding(top = 8.dp), 15.sp, color = colors.ink2,
        lineSpacing = 3f, align = TextAlign.Center, isBalanced = true,
    )
    Selectable(Modifier.widthIn(max = 420.dp).padding(top = 20.dp)) {
        Text(
            CoreText.localized(issue.detail), Modifier.fillMaxWidth().background(colors.wash, RoundedCornerShape(16.dp)).padding(14.dp), 13.sp, color = colors.ink3, isMono = true,
        )
    }
}
