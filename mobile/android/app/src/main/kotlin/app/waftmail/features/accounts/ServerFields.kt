package app.waftmail.features.accounts

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import app.waftmail.R
import app.waftmail.ui.CellGroup
import app.waftmail.ui.Keys
import app.waftmail.ui.Segments
import app.waftmail.ui.ToggleCell
import app.waftmail.ui.Unfolding
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.str
import app.waftmail.ui.text

/** The servers a form asks for: what is typed is in the fields, the rest in the draft. */
@Stable
class ServerEntry {
    class Fields {
        val host = TextFieldState()
        val port = TextFieldState()

        internal fun read(line: ServerLine) = line.copy(host = host.words, port = port.words)
        internal fun write(line: ServerLine) {
            host.words = line.host
            port.words = line.port
        }
    }

    private var rest by mutableStateOf(ServerDraft())
    private val imap = Fields()
    private val pop3 = Fields()
    private val smtp = Fields()
    val loginName = TextFieldState()

    var draft: ServerDraft
        get() = rest.copy(imap = imap.read(rest.imap), pop3 = pop3.read(rest.pop3), smtp = smtp.read(rest.smtp), loginName = loginName.words)
        set(value) {
            rest = value
            imap.write(value.imap)
            pop3.write(value.pop3)
            smtp.write(value.smtp)
            loginName.words = value.loginName
        }

    init {
        draft = rest
    }

    fun of(role: ServerRole): Fields = when (role) {
        ServerRole.Imap -> imap
        ServerRole.Pop3 -> pop3
        ServerRole.Smtp -> smtp
    }

    /** The two usually stand side by side under names that differ in one word. */
    fun suggestOutgoing() {
        val servers = draft
        if (servers.smtp.host.isEmpty() && servers.incoming.name.isNotEmpty()) smtp.host.words = ServerDraft.usualOutgoingHost(servers.incoming.name)
    }
}

/** The servers of a mailbox, to fill in or to correct. [address] signs in unless another name is given. */
@Composable
fun ServerFields(entry: ServerEntry, address: String, focus: EntryFocus, onAction: () -> Unit) {
    val servers = entry.draft
    val incoming = servers.incoming
    CellGroup(str(R.string.servers), if (servers.usesPop3) str(R.string.with_pop3_marking_as_read_archiving) else null) {
        val protocol = str(R.string.incoming_protocol)
        Box(Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(horizontal = 16.dp).semantics { contentDescription = protocol }, Alignment.Center) {
            Segments(listOf("IMAP", "POP3"), if (servers.usesPop3) 1 else 0) { entry.draft = entry.draft.copy(usesPop3 = it == 1) }
        }
        ServerHostCell(str(R.string.incoming), entry, incoming, if (servers.usesPop3) "pop.example.com" else "imap.example.com", EntryField.Incoming, focus) {
            focus.goTo(if (!incoming.isUsualPort) EntryField.IncomingPort else if (servers.isReceiveOnly) EntryField.LoginName else EntryField.Outgoing)
        }
        ServerPortCell(entry, incoming, true, EntryField.IncomingPort, focus) { focus.goTo(if (servers.isReceiveOnly) EntryField.LoginName else EntryField.Outgoing) }
        Unfolding(!servers.isReceiveOnly) {
            ServerHostCell(str(R.string.outgoing), entry, servers.smtp, "smtp.example.com", EntryField.Outgoing, focus) {
                focus.goTo(if (servers.smtp.isUsualPort) EntryField.LoginName else EntryField.OutgoingPort)
            }
        }
        ServerPortCell(entry, servers.smtp, !servers.isReceiveOnly, EntryField.OutgoingPort, focus) { focus.goTo(EntryField.LoginName) }
        EntryTextCell(str(R.string.username), entry.loginName, address.ifEmpty { str(R.string.same_as_the_email_address) }, EntryField.LoginName, focus, action = ImeAction.Go, onAction = onAction)
        ToggleCell(str(R.string.receive_only_2), isOn = servers.isReceiveOnly) { entry.draft = entry.draft.copy(isReceiveOnly = it) }
    }
}

/** The name of a server and, behind it, the port with its kind of encryption. */
@Composable
fun ServerHostCell(label: String, entry: ServerEntry, line: ServerLine, prompt: String, field: EntryField, focus: EntryFocus, onAction: () -> Unit) {
    val menu = rememberMenu {
        for (encryption in Encryption.entries) {
            val port = ServerLine.usualPort(line.role, encryption)
            item("$port · ${encryption.title}", isChecked = line.isUsualPort && line.encryption == encryption) { entry.draft = entry.draft.run { with(line.usual(encryption)) } }
        }
        line()
        item(text(R.string.other_port)) {
            entry.of(line.role).port.words = ""
            focus.goTo(if (field == EntryField.Incoming) EntryField.IncomingPort else EntryField.OutgoingPort)
        }
    }
    EntryCell(label, field, focus) {
        EntryInput(label, entry.of(line.role).host, prompt, field, focus, EntryKind.Host, onAction = onAction)
        ChoiceMark(line.port.takeIf { line.isUsualPort }, str(R.string.port), "${line.port} ${line.encryption.title}", menu.anchor, menu::open)
    }
}

/** A port of its own, with the kind of encryption that nobody can guess then. It is there while the port of a server that [isWanted] is not a usual one. */
@Composable
fun ServerPortCell(entry: ServerEntry, line: ServerLine, isWanted: Boolean, field: EntryField, focus: EntryFocus, onAction: () -> Unit) {
    val label = str(R.string.port)
    Unfolding(isWanted && !line.isUsualPort) {
        EntryCell(label, field, focus) {
            EntryInput(label, entry.of(line.role).port, ServerLine.usualPort(line.role, line.encryption).toString(), field, focus, keys = Keys.plain(ImeAction.Next, KeyboardType.Number), onAction = onAction)
            Segments(Encryption.entries.map { it.title }, line.encryption.ordinal, Modifier.width(174.dp)) {
                entry.draft = entry.draft.with(line.copy(encryption = Encryption.entries[it]))
            }
        }
    }
}
