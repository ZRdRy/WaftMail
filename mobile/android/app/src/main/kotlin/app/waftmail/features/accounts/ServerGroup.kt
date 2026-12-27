package app.waftmail.features.accounts

import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.waftmail.R
import app.waftmail.core.Account
import app.waftmail.core.AuthMethod
import app.waftmail.core.OutgoingServer
import app.waftmail.core.ProviderPreset
import app.waftmail.core.ServerConfig
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.Cell
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellValue
import app.waftmail.ui.FittedSheet
import app.waftmail.ui.HoldSheet
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.Mark
import app.waftmail.ui.SheetFooter
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.Text
import app.waftmail.ui.ToggleCell
import app.waftmail.ui.WideButton
import app.waftmail.ui.colors
import app.waftmail.ui.str
import app.waftmail.ui.tappable
import app.waftmail.ui.text

/** How the app signs in to the mailbox, where its mail comes from and where it goes. */
@Composable
fun ServerGroup(account: Account) = CellGroup(str(R.string.servers)) {
    val config = account.serverConfig
    val isWeb = account.authMethod == AuthMethod.Oauth
    if (isWeb) {
        Cell(str(R.string.sign_in_3)) { CellValue(str(account.connection), Mark.None, 240.dp) }
    } else {
        ServerCell(str(R.string.incoming), config.incomingLine)
        if (!config.receivesOnly) {
            ServerCell(str(R.string.outgoing), config.outgoingLine, Modifier.tappable { openOutgoing(account, config.outgoing) }) { CellValue() }
        }
        ServerCell(str(R.string.username), config.loginName ?: account.email)
    }
    Cell(if (isWeb) str(R.string.reauthorize) else str(R.string.update_password_2), color = colors.brandText, onClick = { app.router.present(SheetRoute.FixAccount(account.id)) })
}

@Composable
private fun ServerCell(label: String, value: String, modifier: Modifier = Modifier, trailing: @Composable RowScope.() -> Unit = {}) = LabelledRow(
    label,
    modifier.clearAndSetSemantics {
        contentDescription = label
        stateDescription = value
    },
) {
    Text(value, Modifier.weight(1f).padding(vertical = 14.dp), lines = 1, overflow = TextOverflow.MiddleEllipsis)
    trailing()
}

/** Whether the mailbox only receives. It starts sending once an outgoing server has let it in. */
@Composable
fun ReceiveOnlyCell(account: Account) {
    // What the switch shows while the change is on its way.
    var wanted by remember { mutableStateOf<Boolean?>(null) }
    fun change(receivesOnly: Boolean, work: suspend () -> Unit) {
        wanted = receivesOnly
        app.attempt {
            try {
                work()
            } finally {
                wanted = null
            }
        }
    }
    ToggleCell(
        str(R.string.receive_only_2), if (wanted == false) str(R.string.checking_the_outgoing_server) else null, isOn = wanted ?: account.serverConfig.receivesOnly, isEnabled = wanted == null,
    ) { on ->
        change(on) {
            if (!on) return@change startSending(account)
            val before = account.serverConfig.outgoing
            app.core.updateOutgoing(account.id, null)
            app.reload()
            app.toasts.show(text(R.string.receive_only_3, app.name(account)), undo = before?.let { server ->
                {
                    change(false) {
                        app.core.updateOutgoing(account.id, server)
                        app.reload()
                    }
                }
            })
        }
    }
}

private suspend fun startSending(account: Account) {
    val server = account.serverConfig.likelyOutgoing(runCatching { app.core.providerPresets() }.getOrDefault(emptyList()))
    try {
        send(account, server)
    } catch (error: Exception) {
        openOutgoing(account, server, if (error is Obstacle) error.issue else account.explain(error, server.host))
    }
}

private suspend fun send(account: Account, server: OutgoingServer) {
    if (!HomeNetwork.mayReach(server.host)) throw Obstacle(ConnectionIssue.NotAllowed)
    app.core.updateOutgoing(account.id, server)
    app.reload()
    app.toasts.show(text(R.string.can_send_now, app.name(account)))
}

private fun Account.explain(error: Throwable, host: String): ConnectionIssue =
    ConnectionIssue.read(error, MailService.of(provider).secret, app.isOffline, HomeNetwork.hasHost(host))

private fun openOutgoing(account: Account, server: OutgoingServer?, issue: ConnectionIssue? = null) =
    app.router.present(SheetRoute.Own("outgoing") { OutgoingSheet(account, server, issue) })

/** Where the mail of a mailbox goes out. Nothing is saved before the server has let it in. [issue]: why [server] did not work. */
@Composable
private fun OutgoingSheet(account: Account, server: OutgoingServer?, issue: ConnectionIssue?) {
    val sheet = LocalSheet.current
    val entry = remember {
        ServerEntry().apply { if (server != null) draft = draft.with(ServerLine.of(ServerRole.Smtp, server.host, server.port, Encryption.of(server.tls))) }
    }
    val job = remember { SheetJob().also { it.issue = issue } }
    val focus = rememberEntryFocus()
    fun save() {
        val line = entry.draft.smtp
        if (!line.isComplete) return focus.goTo(if (line.name.isEmpty()) EntryField.Outgoing else EntryField.OutgoingPort)
        focus.goTo(null)
        job.run({ account.explain(it, line.name) }) {
            send(account, OutgoingServer(line.name, line.number, line.encryption.id))
            sheet?.close()
        }
    }
    HoldSheet(job.isRunning)
    FittedSheet({ SheetHeader(str(R.string.outgoing_server)) }, {
        SheetFooter { WideButton(if (job.isRunning) str(R.string.verifying) else str(R.string.verify_and_save), isBusy = job.isRunning, onClick = ::save) }
    }) {
        val line = entry.draft.smtp
        CellGroup(footer = str(R.string.waft_signs_in_once_with_the), bottom = 12.dp) {
            ServerHostCell(str(R.string.outgoing), entry, line, "smtp.example.com", EntryField.Outgoing, focus, ::save)
            ServerPortCell(entry, line, true, EntryField.OutgoingPort, focus, ::save)
        }
        SheetIssue(job)
    }
}

private val ServerConfig.outgoing: OutgoingServer? get() = if (receivesOnly || smtpHost.isEmpty()) null else OutgoingServer(smtpHost, smtpPort, smtpTls)

/** Where a mailbox that has only received so far probably sends. */
private fun ServerConfig.likelyOutgoing(presets: List<ProviderPreset>): OutgoingServer {
    val incoming = pop3?.host ?: imapHost
    val known = presets.firstOrNull { it.imapHost == incoming }
    return if (known != null) OutgoingServer(known.smtpHost, known.smtpPort, known.smtpTls) else OutgoingServer(ServerDraft.usualOutgoingHost(incoming), 465, Encryption.Tls.id)
}
