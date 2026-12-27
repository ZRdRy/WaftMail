package app.waftmail.features.compose.rules

import app.waftmail.features.compose.text.HtmlText

/** Somebody a message goes to. A name with an address in it is none: whoever writes can call themselves like somebody else. */
@ConsistentCopyVisibility
data class Recipient private constructor(val email: String, val name: String) {
    val id: String get() = email.lowercase()

    /** The name, or the address when nobody knows one. */
    val title: String get() = name.ifEmpty { email }
    val isSendable: Boolean get() = AddressRules.isSendable(email)

    /** An address whose end is missing, unlike a name that nobody knows the address of. */
    val lacksEnding: Boolean get() = !isSendable && !AddressRules.isIncomplete(email) && email.none(Char::isWhitespace)

    companion object {
        operator fun invoke(email: String, name: String = "") = Recipient(email, if (name.equals(email, ignoreCase = true) || AddressRules.hasAddress(name)) "" else name)
    }
}

/** Reading and completing typed mail addresses. */
object AddressRules {
    private const val SEPARATORS = ",;，；、\t\n\r"

    /**
     * The people in typed or pasted text: `a@example.com; Lin <lin@example.com>`. Words that are not an
     * address are kept as they are, so that they can be corrected.
     */
    fun parse(text: String): List<Recipient> = pieces(text).flatMap(::people)

    /** Splits at commas, semicolons and line ends that are not part of a quoted name. */
    private fun pieces(text: String): List<String> {
        val pieces = arrayListOf(StringBuilder())
        var isQuoted = false
        for (letter in text) {
            if (letter == '"') isQuoted = !isQuoted
            if (!isQuoted && letter in SEPARATORS) pieces += StringBuilder() else pieces.last().append(letter)
        }
        return pieces.map { HtmlText.trimmed(it.toString()) }.filter { it.isNotEmpty() }
    }

    private fun people(piece: String): List<Recipient> {
        val brackets = brackets.findAll(piece).filter { it.groupValues[1].isNotBlank() }.toList()
        // What else is in brackets belongs to the name.
        val addresses = brackets.filter { '@' in it.value }.ifEmpty { brackets.takeLast(1) }
        if (addresses.isNotEmpty()) {
            var end = 0
            val people = addresses.map { address ->
                val name = piece.substring(end, address.range.first)
                end = address.range.last + 1
                Recipient(withoutScheme(HtmlText.trimmed(address.groupValues[1])), tidyName(name))
            }
            val rest = piece.substring(end)
            return people + if ('@' in rest) parse(rest) else emptyList()
        }
        val words = piece.split(spaces).filter { it.isNotEmpty() }
        if (words.none { '@' in it }) return listOf(Recipient(piece))
        val people = ArrayList<Recipient>()
        val name = ArrayList<String>()
        for (word in words) {
            if ('@' !in word) {
                name += word
                continue
            }
            people += Recipient(withoutScheme(word.trim { it in "()<>[]\"'" }), tidyName(name.joinToString(" ")))
            name.clear()
        }
        return people
    }

    private val spaces = Regex("\\s+")
    private val brackets = Regex("<([^<>]*)>")

    private fun withoutScheme(address: String): String =
        if (address.startsWith("mailto:", ignoreCase = true)) address.drop(7).substringBefore('?') else address

    private fun tidyName(name: String): String = name.trim { it in "\"'()（）<>" || HtmlText.isSpace(it) }

    /** Whether one of the [words] looks like an address. */
    fun hasAddress(words: String): Boolean = '@' in words && words.split(spaces).any { !isIncomplete(it) }

    /**
     * Who of [others] was meant by what was typed: the one with this address, or the only one of this name.
     * Whoever has another's address for a name is never meant.
     */
    fun known(typed: Recipient, others: List<Recipient>): Recipient? = others.firstOrNull { it.id == typed.id }
        ?: if ('@' in typed.email) null else others.filter { it.name.equals(typed.email, ignoreCase = true) }.distinctBy { it.id }.singleOrNull()

    /** Nothing before or after the `@`, or none at all. */
    fun isIncomplete(address: String): Boolean {
        val mailbox = mailbox(address)
        return mailbox.lastIndexOf('@').let { it <= 0 || it == mailbox.lastIndex }
    }

    /** Whether mail can be sent there as it stands. `name@example` without the end cannot. */
    fun isSendable(address: String): Boolean =
        !isIncomplete(address) && ('<' in address || address.none(Char::isWhitespace)) && domain(address) != null

    /** One that can be sent to and needs nothing more, as far as anybody can tell: no domain ends in a single letter. */
    fun isWhole(address: String): Boolean = isSendable(address) && domain(address).orEmpty().substringAfterLast('.').length > 1

    private fun mailbox(address: String): String {
        val open = address.lastIndexOf('<')
        if (open < 0 || !address.endsWith('>')) return address
        val inner = address.substring(open + 1, address.length - 1)
        return if (inner.isEmpty() || '>' in inner) address else inner
    }

    /** The part after the `@`, when it is complete. */
    fun domain(address: String): String? {
        val mailbox = mailbox(HtmlText.trimmed(address))
        val at = mailbox.lastIndexOf('@')
        return if (at < 0) null else mailbox.substring(at + 1).takeIf(::isDeliverable)
    }

    private fun isDeliverable(domain: String): Boolean {
        if (domain.startsWith('[')) return domain.length > 2 && domain.endsWith(']')
        val labels = domain.split('.')
        return labels.size >= 2 && labels.all { it.isNotEmpty() }
    }

    /** The address and what there is of its domain, while one address is being typed. */
    fun typedDomain(text: String): Pair<String, String>? {
        val typed = HtmlText.trimmed(text)
        val at = typed.lastIndexOf('@')
        return if (at <= 0 || typed.any { it.isWhitespace() || it in "<>,;，；、" }) null else typed.take(at) to typed.drop(at + 1)
    }

    /** Addresses that complete `name@exam` with the domains already known, in their order. */
    fun completions(text: String, domains: Iterable<String>, limit: Int): List<String> {
        val (name, partial) = typedDomain(text) ?: return emptyList()
        return domains.asSequence().distinctBy { it.lowercase() }
            .filter { it.startsWith(partial, ignoreCase = true) && it.length > partial.length && isDeliverable(it) }
            .take(limit).map { "$name@$it" }.toList()
    }
}

/** What is typed as the address of a link. */
object LinkRules {
    private val scheme = Regex("^([A-Za-z][A-Za-z0-9+.\\-]*):")

    fun address(typed: String): String? {
        val text = HtmlText.trimmed(typed)
        if (text.isEmpty() || text.any(Char::isWhitespace)) return null
        val scheme = scheme.find(text)?.groupValues?.get(1)?.lowercase()
        if (scheme in setOf("http", "https", "mailto", "tel")) return text
        // `example.com:8080` has no scheme, although it looks like one.
        if (scheme != null && '.' !in scheme) return null
        return if (AddressRules.isSendable(text)) "mailto:$text" else "https://$text"
    }
}
