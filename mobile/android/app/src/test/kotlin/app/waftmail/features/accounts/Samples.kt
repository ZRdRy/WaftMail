package app.waftmail.features.accounts

import app.waftmail.core.AutoconfigResult
import app.waftmail.core.Pop3Security

/** What a search for the servers of studio.example found. */
fun found(source: String) = AutoconfigResult(
    found = true, imapHost = "imap.studio.example", imapPort = 993, imapTls = true, smtpHost = "smtp.studio.example", smtpPort = 465, smtpTls = "tls",
    source = source, imapVerified = true, smtpVerified = true, pop3Only = false, needsImapId = false,
)

val popOnly = found("pop3").copy(
    found = false, imapHost = "", imapVerified = false, pop3Only = true,
    pop3Host = "pop.studio.example", pop3Port = 110, pop3Security = Pop3Security.StartTls,
)
