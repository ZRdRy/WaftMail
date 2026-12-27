package app.waftmail.features.accounts

import app.waftmail.R
import app.waftmail.core.AutoconfigResult
import app.waftmail.core.CoreText
import app.waftmail.core.ProviderKind
import app.waftmail.features.accounts.ConnectionIssue.Remedy

/** Where looking for the servers of a mail domain has got to. */
sealed interface ServerSearch {
    val domain: String? get() = null

    data object Idle : ServerSearch

    /** One of the services on the list hands out these addresses: there is nothing to look for. */
    data class Known(override val domain: String, val kind: ProviderKind) : ServerSearch

    data class Running(override val domain: String) : ServerSearch

    data class Finished(override val domain: String, val result: AutoconfigResult) : ServerSearch

    data class Failed(override val domain: String, val message: String) : ServerSearch

    /** Good news about what was found: a title, and a word more. */
    fun confirmation(receivesOnly: Boolean): Pair<Phrase, Phrase>? = when (this) {
        is Known -> Phrase(R.string.found_the_servers_for, domain) to Phrase(R.string.mail_provider, MailService.of(kind).title)
        is Finished -> when {
            issue(receivesOnly) != null -> null
            result.pop3Only -> Phrase(R.string.found_the_pop3_server_for, domain) to Phrase(R.string.marking_as_read_archiving_and_deleting)
            else -> Phrase(R.string.found_the_servers_for, domain) to when {
                result.provider != null -> Phrase(R.string.mail_provider, MailService.of(result.provider).title)
                receivesOnly -> Phrase(R.string.incoming_2, result.imapHost)
                else -> Phrase(R.string.incoming_outgoing, result.imapHost, result.smtpHost)
            }
        }
        else -> null
    }

    /** What stands in the way, or has to be decided first. */
    fun issue(receivesOnly: Boolean): ConnectionIssue? = when (this) {
        is Failed -> ConnectionIssue(
            Phrase(R.string.couldnt_look_up_the_servers_for, domain), Phrase(R.string.check_your_network_or_enter_the), CoreText.localized(message), Remedy.SearchAgain,
        )
        is Finished -> result.issue(domain, receivesOnly)
        else -> null
    }
}

/** Trying to connect to these servers makes sense. */
val AutoconfigResult.isWorthTrying: Boolean
    get() = unsupported == null && tlsProblem == null && provider != ProviderKind.Outlook && (found || pop3Only)

private fun AutoconfigResult.issue(domain: String, receivesOnly: Boolean): ConnectionIssue? = when {
    unsupported == "proton" -> ConnectionIssue(
        Phrase(R.string.this_mailbox_cant_be_added_on),
        Phrase(R.string.mail_for_is_hosted_by_proton, domain), remedy = Remedy.ChooseAnother,
    )
    unsupported == "tuta" -> ConnectionIssue(
        Phrase(R.string.this_mailbox_cant_be_added), Phrase(R.string.mail_for_is_hosted_by_tuta, domain), remedy = Remedy.ChooseAnother,
    )
    unsupported != null ->
        ConnectionIssue(Phrase(R.string.this_mailbox_cant_be_added), Phrase(R.string.the_mail_service_of_doesnt_allow, domain), remedy = Remedy.ChooseAnother)
    tlsProblem == "outdated" -> ConnectionIssue(
        Phrase(R.string.the_servers_encryption_is_outdated), Phrase(R.string.only_offers_outdated_encryption_so_waft, imapHost), remedy = Remedy.EditServers,
    )
    tlsProblem != null -> ConnectionIssue(
        Phrase(R.string.the_servers_certificate_cant_be_verified),
        Phrase(R.string.the_certificate_of_may_be_self, imapHost), remedy = Remedy.EditServers,
    )
    provider == ProviderKind.Outlook -> ConnectionIssue(
        Phrase(R.string.this_mailbox_signs_in_with_microsoft), Phrase(R.string.mail_for_is_hosted_by_microsoft, domain), remedy = Remedy.SignInWithMicrosoft,
    )
    pop3Only || source == "builtin" || imapVerified && (smtpVerified || receivesOnly) -> null
    imapVerified -> ConnectionIssue(
        Phrase(R.string.only_the_incoming_server_was_found), Phrase(R.string.answers_but_no_outgoing_server_was, imapHost),
        remedy = Remedy.ReceiveOnly, concernsServers = true,
    )
    found -> ConnectionIssue(
        Phrase(R.string.the_server_cant_be_reached_right), Phrase(R.string.found_the_servers_published_for_but, domain), remedy = Remedy.SearchAgain,
    )
    else -> ConnectionIssue(
        Phrase(R.string.no_servers_found_for, domain), Phrase(R.string.check_the_address_for_typos_the),
        remedy = Remedy.SearchAgain, concernsServers = true,
    )
}
