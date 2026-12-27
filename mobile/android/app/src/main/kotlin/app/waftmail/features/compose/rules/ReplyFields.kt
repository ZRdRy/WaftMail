package app.waftmail.features.compose.rules

import app.waftmail.core.MessageDetail
import app.waftmail.core.Participant
import app.waftmail.features.compose.text.HtmlText

/** Who an answer goes to, and how it hangs on to the conversation. */
data class ReplyFields(
    val to: List<String>, val cc: List<String>, val subject: String,
    /** The message it answers. */
    val answers: String?, val notice: Notice?,
) {
    enum class Mode { Reply, ReplyAll, Forward }

    /** The answer goes to somebody else than the sender, or may. */
    sealed interface Notice {
        data class Elsewhere(val sender: String, val targets: List<String>) : Notice

        /** Mail from before reply addresses were kept. */
        data object Unknown : Notice
    }

    companion object {
        /**
         * [own]: the address of the mailbox that answers. [others]: the user's other addresses, which
         * "reply all" leaves out.
         */
        fun of(message: MessageDetail, mode: Mode, own: String, others: List<String> = emptyList()): ReplyFields {
            val seen = hashSetOf(key(own))
            val left = others.mapTo(HashSet(), ::key)
            fun distinct(people: List<Participant>, without: Set<String> = emptySet()): List<String> =
                people.map { HtmlText.trimmed(it.email) }.filter { it.isNotEmpty() && key(it) !in without && seen.add(key(it)) }

            val sender = message.from.email
            val isFromSelf = key(own).isNotEmpty() && key(sender) == key(own)
            val replyTo = message.replyTo.orEmpty()
            val isAnswer = mode != Mode.Forward
            val to = when {
                !isAnswer -> emptyList()
                isFromSelf -> distinct(message.to)
                else -> distinct(replyTo.ifEmpty { listOf(message.from) })
            }
            val toOthers = if (mode == Mode.ReplyAll) distinct(message.to, left) else emptyList()
            val cc = if (mode == Mode.ReplyAll) distinct(message.cc, left) else emptyList()
            val prefix = if (isAnswer) "Re:" else "Fwd:"
            val notice = when {
                !isAnswer -> null
                !isFromSelf && replyTo.any { key(it.email) != key(sender) } -> Notice.Elsewhere(sender, replyTo.map { it.email })
                message.replyTo == null -> Notice.Unknown
                else -> null
            }
            return ReplyFields(
                to + toOthers, cc, if (message.subject.startsWith(prefix, ignoreCase = true)) message.subject else "$prefix ${message.subject}",
                message.rfcMessageId.takeIf { isAnswer }, notice,
            )
        }

        private fun key(address: String) = HtmlText.trimmed(address).lowercase()

        /** The message an answer to a conversation goes to: the latest one that is not a draft. */
        fun latest(messages: List<MessageDetail>): MessageDetail? = messages.lastOrNull { !it.isDraft } ?: messages.lastOrNull()
    }
}
