package app.waftmail.features.accounts

import androidx.annotation.StringRes
import app.waftmail.R
import app.waftmail.core.AutoconfigResult
import app.waftmail.core.Pop3Config
import app.waftmail.core.Pop3Security
import app.waftmail.core.ServerConfig

enum class ServerRole { Imap, Pop3, Smtp }

/** How the connection to a server is kept from others' eyes. [id] is what the mail code calls it. */
enum class Encryption(val id: String, val title: String) {
    Tls("tls", "SSL/TLS"), StartTls("starttls", "STARTTLS");

    companion object {
        fun of(id: String) = entries.firstOrNull { it.id == id } ?: Tls
        fun of(isTls: Boolean) = if (isTls) Tls else StartTls
    }
}

/** One server as it is being filled in. */
data class ServerLine(val role: ServerRole, val host: String = "", val port: String = usualPort(role, Encryption.Tls).toString(), val encryption: Encryption = Encryption.Tls) {
    val name: String get() = host.trim()
    val number: Int get() = port.trim().toIntOrNull() ?: 0
    val isUsualPort: Boolean get() = number == usualPort(role, encryption)
    val isComplete: Boolean get() = name.isNotEmpty() && number in 1..65535

    fun usual(encryption: Encryption) = copy(port = usualPort(role, encryption).toString(), encryption = encryption)

    companion object {
        fun usualPort(role: ServerRole, encryption: Encryption): Int = when (role) {
            ServerRole.Imap -> if (encryption == Encryption.Tls) 993 else 143
            ServerRole.Pop3 -> if (encryption == Encryption.Tls) 995 else 110
            ServerRole.Smtp -> if (encryption == Encryption.Tls) 465 else 587
        }

        fun of(role: ServerRole, host: String, port: Int, encryption: Encryption) =
            ServerLine(role, host, (if (port > 0) port else usualPort(role, encryption)).toString(), encryption)
    }
}

/** The servers of a mailbox as they are being filled in. */
data class ServerDraft(
    val usesPop3: Boolean = false,
    val imap: ServerLine = ServerLine(ServerRole.Imap),
    val pop3: ServerLine = ServerLine(ServerRole.Pop3),
    val smtp: ServerLine = ServerLine(ServerRole.Smtp),
    /** Only receives: nothing is asked about an outgoing server. */
    val isReceiveOnly: Boolean = false,
    /** What signs in when it is not the address. */
    val loginName: String = "",
    /** The server wants to know which app is calling. */
    val needsImapId: Boolean = false,
) {
    val incoming: ServerLine get() = if (usesPop3) pop3 else imap

    /** The first field that still needs something. */
    val missingField: EntryField?
        get() = when {
            !incoming.isComplete -> if (incoming.name.isEmpty()) EntryField.Incoming else EntryField.IncomingPort
            !isReceiveOnly && !smtp.isComplete -> if (smtp.name.isEmpty()) EntryField.Outgoing else EntryField.OutgoingPort
            else -> null
        }

    /** With another server in the place of its kind. */
    fun with(line: ServerLine) = when (line.role) {
        ServerRole.Imap -> copy(imap = line)
        ServerRole.Pop3 -> copy(pop3 = line)
        ServerRole.Smtp -> copy(smtp = line)
    }

    /** With what a search found. */
    fun filled(found: AutoconfigResult): ServerDraft {
        val pop3 = if (found.pop3Host != null && found.pop3Port != null) {
            val isTls = found.pop3Security?.let { it == Pop3Security.Tls } ?: (found.pop3Port != 110)
            ServerLine.of(ServerRole.Pop3, found.pop3Host, found.pop3Port, Encryption.of(isTls))
        } else {
            ServerLine(ServerRole.Pop3)
        }
        return copy(
            usesPop3 = found.pop3Only && pop3.host.isNotEmpty(),
            imap = ServerLine.of(ServerRole.Imap, found.imapHost, found.imapPort, Encryption.of(found.imapTls)),
            pop3 = pop3,
            smtp = ServerLine.of(ServerRole.Smtp, found.smtpHost, found.smtpPort, Encryption.of(found.smtpTls)),
            needsImapId = found.needsImapId,
        )
    }

    fun config(address: String) = ServerConfig(
        imapHost = imap.name, imapPort = imap.number, imapTls = imap.encryption == Encryption.Tls,
        pop3 = if (usesPop3) Pop3Config(pop3.name, pop3.number, if (pop3.encryption == Encryption.Tls) Pop3Security.Tls else Pop3Security.StartTls) else null,
        receiveOnly = if (isReceiveOnly) true else null,
        smtpHost = if (isReceiveOnly) "" else smtp.name, smtpPort = if (isReceiveOnly) 0 else smtp.number,
        smtpTls = if (isReceiveOnly) "" else smtp.encryption.id,
        needsImapId = needsImapId,
        loginName = loginName.trim().takeUnless { it.isEmpty() || it == address },
    )

    companion object {
        fun of(config: ServerConfig) = ServerDraft(
            usesPop3 = config.pop3 != null,
            imap = ServerLine.of(ServerRole.Imap, config.imapHost, config.imapPort, Encryption.of(config.imapTls)),
            pop3 = config.pop3?.let { ServerLine.of(ServerRole.Pop3, it.host, it.port, Encryption.of(it.security == Pop3Security.Tls)) } ?: ServerLine(ServerRole.Pop3),
            smtp = ServerLine.of(ServerRole.Smtp, config.smtpHost, config.smtpPort, Encryption.of(config.smtpTls)),
            isReceiveOnly = config.receivesOnly,
            loginName = config.loginName.orEmpty(),
            needsImapId = config.needsImapId,
        )

        /** The outgoing server that usually stands beside an incoming one: `smtp.` for `imap.`. */
        fun usualOutgoingHost(incoming: String): String =
            listOf("imap.", "pop3.", "pop.").firstOrNull(incoming::startsWith)?.let { "smtp." + incoming.removePrefix(it) } ?: incoming
    }
}

/** Where mail comes from and where it goes, as `host : port`. */
val ServerConfig.incomingLine: String get() = pop3?.let { "${it.host} : ${it.port}" } ?: "$imapHost : $imapPort"
val ServerConfig.outgoingLine: String get() = "$smtpHost : $smtpPort"
val ServerConfig.receivesOnly: Boolean get() = receiveOnly == true

/** Where a Zoho mailbox is kept: there are several places, and only its owner knows in which. */
enum class ZohoPlan(@StringRes val title: Int, val incoming: String, val outgoing: String) {
    Standard(R.string.personal_com, "imap.zoho.com", "smtp.zoho.com"),
    Organisation(R.string.paid_organization_com, "imappro.zoho.com", "smtppro.zoho.com"),
    Other(R.string.other_data_center, "", "");

    companion object {
        fun of(servers: ServerDraft) = entries.firstOrNull { it != Other && it.incoming == servers.imap.name } ?: Other
    }
}
