package app.waftmail.features.accounts

/**
 * A mail address as it is being typed: a name in front of one of the service's domains or, as soon as
 * it contains an "@", the whole address.
 */
data class AddressDraft(
    val text: String = "",
    /** Those the service hands out, the usual one first. */
    val domains: List<String> = emptyList(),
    /** `null` while the whole address is written out. */
    private val domain: String? = domains.firstOrNull(),
) {
    private val typed get() = text.trim()
    private val name get() = typed.substringBefore('@')

    /** The domain that stands behind what is typed. */
    val suffix: String? get() = domain.takeUnless { '@' in text }

    val address: String get() = suffix?.takeIf { typed.isNotEmpty() }?.let { "$typed@$it" } ?: typed

    val isComplete: Boolean get() = address.matches(WHOLE)

    /** Its domain, once there is one whose servers can be looked for. */
    val mailDomain: String? get() = if (isComplete) domainOf(address) else null

    /**
     * Once the field is left: an address on one of the service's domains shows in its two parts again,
     * and an empty field has its usual domain back.
     */
    fun settled(): AddressDraft {
        if (typed.isEmpty()) return AddressDraft(domains = domains)
        val own = domainOf(typed)?.takeIf { it in domains } ?: return this
        return copy(text = name, domain = own)
    }

    fun at(domain: String) = copy(text = name, domain = domain)

    /** For an address on a domain that is not on the list. */
    fun writtenOut() = copy(text = if (name.isEmpty()) text else "$name@", domain = null)

    companion object {
        private val WHOLE = Regex("""[^\s@<>]+@[^\s@<>]+""")

        /** The part of an address behind the "@", when it has a dot. */
        fun domainOf(address: String): String? =
            address.substringAfterLast('@', "").trim().lowercase().removeSuffix(".").takeIf { '.' in it }
    }
}
