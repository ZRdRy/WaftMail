package app.waftmail.features.compose.page

import android.content.Intent
import android.net.Uri
import android.provider.ContactsContract.CommonDataKinds.Email
import android.provider.ContactsContract.Data
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.waftmail.R
import app.waftmail.features.compose.message.ComposeModel
import app.waftmail.features.compose.message.ComposeModel.Field
import app.waftmail.features.compose.rules.Recipient
import app.waftmail.features.compose.text.HtmlText
import app.waftmail.stores.app
import app.waftmail.ui.Avatar
import app.waftmail.ui.BlankState
import app.waftmail.ui.CellIcon
import app.waftmail.ui.CellValue
import app.waftmail.ui.GivesWay
import app.waftmail.ui.Haptic
import app.waftmail.ui.Icon
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.Motion
import app.waftmail.ui.RoundButton
import app.waftmail.ui.SearchField
import app.waftmail.ui.SheetColumn
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.Text
import app.waftmail.ui.aboveKeyboard
import app.waftmail.ui.cardRow
import app.waftmail.ui.colors
import app.waftmail.ui.fillsSheet
import app.waftmail.ui.str
import app.waftmail.ui.tappable
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Choosing several people at once, those written to most first. The phone's own contacts are one tap further. */
@Composable
internal fun ContactPicker(model: ComposeModel) = SheetColumn(Modifier.aboveKeyboard(), isFull = true) {
    val sheet = LocalSheet.current
    val state = rememberTextFieldState()
    val query = HtmlText.trimmed(state.text.toString())
    var people by remember { mutableStateOf<List<Recipient>?>(null) }
    LaunchedEffect(query) {
        if (people != null) delay(80)
        people = runCatching { app.core.contacts(query) }.getOrNull()?.map { Recipient(it.email, it.name) } ?: return@LaunchedEffect
    }
    GivesWay(1) { SheetHeader(str(R.string.choose_contacts)) { RoundButton(R.drawable.ic_check, str(R.string.done), isProminent = true) { sheet?.close() } } }
    SearchField(state, str(R.string.search_name_or_address), Modifier.padding(start = 16.dp, end = 16.dp, bottom = 12.dp))
    val found = people ?: return@SheetColumn
    LazyColumn(Modifier.fillsSheet().fillMaxWidth(), contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 24.dp)) {
        if (query.isEmpty()) item("phone") { PhoneContacts(model) }
        if (found.isEmpty()) item("none") {
            BlankState(if (query.isEmpty()) str(R.string.no_contacts_yet) else str(R.string.no_results), if (query.isEmpty()) str(R.string.people_you_exchange_mail_with_appear) else null, Modifier.padding(top = 40.dp), isSmall = true)
        }
        itemsIndexed(found, { _, person -> person.id }) { at, person -> PersonRow(model, person, Modifier.cardRow(at == 0, at == found.lastIndex, 60.dp)) }
    }
}

@Composable
private fun PersonRow(model: ComposeModel, person: Recipient, modifier: Modifier) {
    val isChosen = model[Field.To].any { it.id == person.id }
    Row(
        modifier.tappable {
            Haptic.tick()
            if (isChosen) model.remove(person, Field.To) else model.add(listOf(person), Field.To)
        }.semantics { selected = isChosen }.padding(horizontal = 16.dp, vertical = 9.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        Avatar(person.name, person.email, size = 32.dp)
        PersonName(person, Modifier.weight(1f))
        Tick(isChosen)
    }
}

@Composable
private fun Tick(isOn: Boolean) {
    val on by animateFloatAsState(if (isOn) 1f else 0f, Motion.quick())
    val brand = colors.brand
    val ring = colors.ink4
    Box(Modifier.size(25.dp), Alignment.Center) {
        Canvas(Modifier.size(25.dp)) {
            val line = 1.6.dp.toPx()
            drawCircle(ring, (size.minDimension - line) / 2, style = Stroke(line), alpha = 1 - on)
            drawCircle(brand, size.minDimension / 2 * (0.7f + 0.3f * on), alpha = on)
        }
        Icon(R.drawable.ic_check, Modifier.graphicsLayer { alpha = on }, 17.dp, Color.White)
    }
}

/** The contacts app of the phone lets somebody be chosen there, and hands over only that one address. */
@Composable
private fun PhoneContacts(model: ComposeModel) {
    val picker = rememberLauncherForActivityResult(StartActivityForResult()) { result ->
        val chosen = result.data?.data ?: return@rememberLauncherForActivityResult
        app.scope.launch { read(chosen)?.let { model.add(listOf(it), Field.To) } }
    }
    Row(
        Modifier.padding(bottom = 14.dp).cardRow(isFirst = true, isLast = true).tappable { picker.start(Intent(Intent.ACTION_PICK).setType(Email.CONTENT_TYPE)) }.padding(horizontal = 16.dp, vertical = 13.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        CellIcon(R.drawable.ic_contacts)
        Text(str(R.string.choose_from_phone_contacts), Modifier.weight(1f), lines = 1)
        CellValue()
    }
}

private suspend fun read(address: Uri): Recipient? = withContext(Dispatchers.IO) {
    runCatching {
        app.context.contentResolver.query(address, arrayOf(Email.ADDRESS, Data.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) Recipient(HtmlText.trimmed(it.getString(0).orEmpty()), it.getString(1).orEmpty()) else null
        }
    }.getOrNull()?.takeIf { it.email.isNotEmpty() }
}
