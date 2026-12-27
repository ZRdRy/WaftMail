package app.waftmail.features.compose.rules

import app.waftmail.features.compose.text.HtmlText

/** Something about a message that looks like a slip. */
sealed interface SendWarning {
    /** The answer goes to somebody else than the sender. */
    data class Reply(val notice: ReplyFields.Notice) : SendWarning
    data class AccountChanged(val from: String, val to: String) : SendWarning

    /** An address that is nearly, but not quite, one already known. */
    data class Lookalike(val written: String, val known: Recipient) : SendWarning
    data object MissingAttachment : SendWarning
    data object EmptySubject : SendWarning
}

/** The look at a message before it goes out. It only speaks up when something seems wrong. */
object SendCheck {
    /** The message as it was opened. */
    data class Opened(
        val account: String = "", val recipients: List<Recipient> = emptyList(), val isReply: Boolean = false, val notice: ReplyFields.Notice? = null,
    )

    data class Sending(val account: String, val recipients: List<Recipient>, val subject: String, val text: String, val hasAttachments: Boolean)

    fun warnings(opened: Opened, sending: Sending, contacts: List<Recipient> = emptyList()): List<SendWarning> = buildList {
        if (opened.isReply) {
            if (opened.notice != null) add(SendWarning.Reply(opened.notice))
            if (opened.account.isNotEmpty() && !opened.account.equals(sending.account, ignoreCase = true)) {
                add(SendWarning.AccountChanged(opened.account, sending.account))
            }
        }
        val known = (opened.recipients + contacts).mapTo(HashSet()) { it.id }
        for (person in sending.recipients) {
            if (person.id in known) continue
            val similar = opened.recipients.firstOrNull { opened.isReply && looksLike(person.email, it.email) } ?: contacts.firstOrNull { isSlip(person.email, it.email) }
            if (similar != null) add(SendWarning.Lookalike(person.email, similar))
        }
        if (!sending.hasAttachments && mentionsAttachment("${sending.subject} ${sending.text}")) add(SendWarning.MissingAttachment)
        if (HtmlText.trimmed(sending.subject).isEmpty()) add(SendWarning.EmptySubject)
    }

    private val hints = listOf("附件", "附上", "attached", "attachment", "添付", "ci-joint", "pièce jointe", "pièces jointes", "adjunt")

    fun mentionsAttachment(text: String): Boolean = hints.any { it in text.lowercase() }

    /** In a conversation: a domain that is nearly the same, or the same name somewhere else. */
    private fun looksLike(written: String, known: String): Boolean {
        val (name, domain) = parts(written)
        val (knownName, knownDomain) = parts(known)
        if (domain.isEmpty() || knownDomain.isEmpty() || domain == knownDomain) return false
        return distance(domain, knownDomain) <= 2 || name.length >= 3 && name == knownName
    }

    /** Among all contacts: the same name with a letter or two wrong after the `@`. */
    private fun isSlip(written: String, known: String): Boolean {
        val (name, domain) = parts(written)
        val (knownName, knownDomain) = parts(known)
        return domain.isNotEmpty() && knownDomain.isNotEmpty() && domain != knownDomain && name == knownName && distance(domain, knownDomain) <= 2
    }

    private fun parts(address: String): Pair<String, String> {
        val lower = address.lowercase()
        val at = lower.lastIndexOf('@')
        return if (at < 0) lower.dropLast(1) to lower else lower.take(at) to lower.drop(at + 1)
    }

    /** How many letters have to change to get from one word to the other. */
    private fun distance(a: String, b: String): Int {
        val row = IntArray(b.length + 1) { it }
        for (i in a.indices) {
            var diagonal = row[0]
            row[0] = i + 1
            for (j in b.indices) {
                val above = row[j + 1]
                row[j + 1] = minOf(above + 1, row[j] + 1, diagonal + if (a[i] == b[j]) 0 else 1)
                diagonal = above
            }
        }
        return row[b.length]
    }
}
