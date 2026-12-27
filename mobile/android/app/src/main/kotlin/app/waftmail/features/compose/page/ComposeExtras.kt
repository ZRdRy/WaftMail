package app.waftmail.features.compose.page

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.Account
import app.waftmail.features.compose.ai.Polish
import app.waftmail.features.compose.ai.PolishSheet
import app.waftmail.features.compose.message.ComposeModel
import app.waftmail.features.compose.message.ComposeModel.Field
import app.waftmail.features.compose.rules.LinkRules
import app.waftmail.features.compose.rules.SendWarning
import app.waftmail.stores.Route
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.SheetSize
import app.waftmail.stores.app
import app.waftmail.ui.Cell
import app.waftmail.ui.CellGroup
import app.waftmail.ui.Field
import app.waftmail.ui.FittedSheet
import app.waftmail.ui.Gap
import app.waftmail.ui.Haptic
import app.waftmail.ui.Keys
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.ProviderIcon
import app.waftmail.ui.RequestSoon
import app.waftmail.ui.SheetFooter
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.WideButton
import app.waftmail.ui.colors
import app.waftmail.ui.str

// What opens over the page, each on a sheet of its own. Typing goes on afterwards where it was.

private fun ComposeModel.open(name: String, size: SheetSize = SheetSize.Fitted, content: @Composable () -> Unit) {
    goesOnAt = focus.takeIf { keyboard.isTyping }
    keyboard.hide()
    app.router.present(SheetRoute.Own("$name:$dockId", size, content))
}

/** Goes to a page, such as one of the settings. When that is closed, the message is as it was left. */
fun ComposeModel.goTo(page: Route) {
    // An open panel stays.
    if (keyboard.panel == null) {
        focus?.let { goesOnAt = it }
        keyboard.hide()
    }
    app.router.push(page)
}

fun ComposeModel.pickContacts() = open("contacts", SheetSize.Medium) { ContactPicker(this) }
fun ComposeModel.show(warnings: List<SendWarning>) = open("check") { SendCheckSheet(this, warnings) }
fun ComposeModel.polish(how: Polish) = open("polish", SheetSize.Medium) { PolishSheet(this, how) }
fun ComposeModel.chooseSender(accounts: List<Account>) = open("sender") { SenderSheet(this, accounts) }

fun ComposeModel.askForLink() {
    // The view lets go of its selection as soon as something is typed elsewhere.
    val (from, to) = editor.start to editor.end
    open("link") {
        LinkSheet { address ->
            editor.select(from, to)
            editor.setLink(address)
            goesOnAt = Field.Body
        }
    }
}

@Composable
private fun SenderSheet(model: ComposeModel, accounts: List<Account>) = FittedSheet({ SheetHeader(str(R.string.send_from_another_account)) }) {
    val sheet = LocalSheet.current
    CellGroup {
        for (account in accounts) Cell(account.email, app.name(account), lines = 1, icon = { ProviderIcon(account.provider, email = account.email) }, onClick = {
            Haptic.tick()
            model.setAccount(account.id)
            sheet?.close()
        })
    }
    Gap(12.dp)
}

/** The address for the words that are selected. */
@Composable
private fun LinkSheet(set: (String) -> Unit) = FittedSheet({ SheetHeader(str(R.string.add_link)) }) {
    val sheet = LocalSheet.current
    val state = rememberTextFieldState()
    val focus = remember { FocusRequester() }
    val address = LinkRules.address(state.text.toString())
    focus.RequestSoon()
    fun add() {
        if (address == null) return
        set(address)
        sheet?.close()
    }
    Box(Modifier.padding(horizontal = 16.dp).background(colors.sheetCard, CircleShape).heightIn(min = 50.dp).padding(horizontal = 18.dp), Alignment.CenterStart) {
        Field(state, "https://", Modifier.fillMaxWidth(), 16.5.sp, keyboard = Keys.address(ImeAction.Done), focus = focus, label = str(R.string.add_link), onAction = ::add)
    }
    SheetFooter { WideButton(str(R.string.add), isEnabled = address != null, onClick = ::add) }
}
