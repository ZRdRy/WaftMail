package app.waftmail.features.settings

import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.ui.Bold
import app.waftmail.ui.FittedSheet
import app.waftmail.ui.Icon
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.Logo
import app.waftmail.ui.SheetFooter
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.Text
import app.waftmail.ui.WideButton
import app.waftmail.ui.colors
import app.waftmail.ui.str

/** What this version brings, in a few lines. */
@Composable
fun ReleaseNotesSheet() {
    val sheet = LocalSheet.current
    FittedSheet({ SheetHeader(str(R.string.whats_new_in_this_version)) }) {
        Column(Modifier.padding(start = 24.dp, end = 24.dp, bottom = 14.dp), Arrangement.spacedBy(17.dp)) {
            Logo(64.dp, Modifier.align(Alignment.CenterHorizontally))
            News(R.drawable.ic_air, str(R.string.waft_comes_to_android), str(R.string.the_mail_writing_ai_and_security))
            News(R.drawable.ic_swipe, str(R.string.swipe_to_get_things_done), str(R.string.archive_delete_or_snooze_everything_can))
            News(R.drawable.ic_pin, str(R.string.copy_codes_as_they_arrive), str(R.string.it_drops_down_from_the_top))
            News(R.drawable.ic_fingerprint, str(R.string.app_lock), str(R.string.lend_your_phone_without_worry))
        }
        SheetFooter { WideButton(str(R.string.got_it)) { sheet?.close() } }
    }
}

@Composable
private fun News(@DrawableRes icon: Int, title: String, words: String) = Row(Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}, Arrangement.spacedBy(17.dp)) {
    Icon(icon, Modifier.padding(top = 3.dp), 28.dp, colors.brand)
    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
        Text(title, size = 16.sp, weight = Bold)
        Text(words, size = 15.sp, color = colors.ink2, lineSpacing = 2f)
    }
}
