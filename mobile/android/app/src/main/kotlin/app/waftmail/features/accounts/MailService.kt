package app.waftmail.features.accounts

import androidx.annotation.StringRes
import app.waftmail.R
import app.waftmail.core.AuthMethod
import app.waftmail.core.ProviderKind
import app.waftmail.core.ProviderPreset
import app.waftmail.core.ServerConfig

/** The password a mail app signs in with: what it is called, and what to say about it. */
enum class Secret(
    /** In front of its field. */
    @StringRes val label: Int,
    @StringRes val title: Int,
    /** Above the steps that lead to it. */
    @StringRes val heading: Int,
    /** In the field for a new one. */
    @StringRes val renewal: Int,
    /** Where a new one comes from. */
    @StringRes val origin: Int,
    /** What to say, and to try, when the server turns it down. */
    @StringRes val refused: Int,
    @StringRes val refusedAdvice: Int,
) {
    Password(
        R.string.password, R.string.password, R.string.which_password_to_use, R.string.enter_the_new_password,
        R.string.enter_this_mailboxs_current_password,
        R.string.the_server_rejected_this_password,
        R.string.check_the_email_address_and_password,
    ),
    AppPassword(
        R.string.app_password, R.string.app_password_2, R.string.how_to_get_an_app_password, R.string.paste_the_new_one,
        R.string.you_can_create_app_passwords_on,
        R.string.the_server_rejected_this_password,
        R.string.this_needs_an_app_password_not,
    ),
    Code(
        R.string.auth_code, R.string.auth_code, R.string.how_to_get_an_authorization_code, R.string.paste_the_new_code,
        R.string.you_can_get_an_authorization_code,
        R.string.the_server_rejected_this_authorization_code,
        R.string.the_authorization_code_isnt_your_sign,
    ),

    /** Of company mail, where the administrator decides whether mail apps may sign in. */
    ClientPassword(
        R.string.client_password, R.string.third_party_password, R.string.how_to_get_the_client_password, R.string.paste_the_new_one_2,
        R.string.you_can_generate_the_client_password,
        R.string.the_server_rejected_this_password,
        R.string.this_needs_the_third_party_client,
    );

    /**
     * What is left of a pasted one. Those a service makes are shown in groups of letters, and the spaces
     * between them do not belong to it.
     */
    fun cleaned(typed: String): String = if (this == Password) typed.trim() else typed.filterNot(Char::isWhitespace)
}

/** One thing to do on the way to a password. [page] is where, when it is not the page of the button below. */
class Step(@StringRes val text: Int, val page: String? = null)

/**
 * A mail service the app can add a mailbox of: the domains of its addresses, what its password is called,
 * and how its users get one that lets a mail app in.
 */
class MailService(
    val kind: ProviderKind,
    val title: Phrase,
    /** The domains the service hands out, the usual one first. Companies bring their own. */
    val domains: List<String> = emptyList(),
    /** Addresses on other domains can be mailboxes here as well. */
    private val takesOtherDomains: Boolean = true,
    val secret: Secret = Secret.Password,
    val steps: List<Step> = emptyList(),
    /** A word of caution below the steps. */
    @StringRes val note: Int? = null,
    /** Where the password is made. */
    val page: String? = null,
) {
    /** Where an address on [domain] belongs instead, when it cannot be a mailbox of this service. */
    fun betterMatch(domain: String): MailService? = when {
        domain in domains -> null
        else -> owning(domain) ?: Other.takeUnless { takesOtherDomains }
    }

    /** Whose account signs in where the service asks for one on its web page. */
    val webAccount: Phrase
        get() = when (kind) {
            ProviderKind.Gmail -> Phrase.of("Google")
            ProviderKind.Outlook -> Phrase.of("Microsoft")
            else -> title
        }

    companion object {
        private val NeteaseSteps = listOf(
            Step(R.string.on_the_website_open_pop3_smtp),
            Step(R.string.turn_on_imap_smtp_and_verify),
            Step(R.string.paste_the_authorization_code_here),
        )

        /** In the order they are offered. */
        val all = listOf(
            MailService(
                ProviderKind.Gmail, Phrase.of("Gmail"), listOf("gmail.com", "googlemail.com"), secret = Secret.AppPassword,
                steps = listOf(
                    Step(R.string.turn_on_2_step_verification_for, "https://myaccount.google.com/signinoptions/two-step-verification"),
                    Step(R.string.create_an_app_password_and_name),
                    Step(R.string.paste_the_16_character_password_here),
                ),
                note = R.string.some_work_or_school_accounts_and,
                page = "https://myaccount.google.com/apppasswords",
            ),
            MailService(ProviderKind.Outlook, Phrase.of("Outlook"), listOf("outlook.com", "hotmail.com", "live.com", "msn.com")),
            MailService(
                ProviderKind.Icloud, Phrase.of("iCloud"), listOf("icloud.com", "me.com", "mac.com"), secret = Secret.AppPassword,
                steps = listOf(
                    Step(R.string.open_sign_in_and_security_in),
                    Step(R.string.generate_an_app_specific_password),
                    Step(R.string.paste_the_password_here),
                ),
                page = "https://account.apple.com/account/manage",
            ),
            MailService(
                ProviderKind.Qq, Phrase(R.string.qq_mail), listOf("qq.com", "foxmail.com", "vip.qq.com"), secret = Secret.Code,
                steps = listOf(
                    Step(R.string.on_the_qq_mail_website_open),
                    Step(R.string.turn_on_imap_smtp_and_send),
                    Step(R.string.paste_the_16_character_authorization_code),
                ),
                page = "https://wx.mail.qq.com/account",
            ),
            MailService(
                ProviderKind.Netease163, Phrase(R.string.netease_163_mail), listOf("163.com"), takesOtherDomains = false, secret = Secret.Code,
                steps = NeteaseSteps, page = "https://mail.163.com",
            ),
            MailService(
                ProviderKind.Netease126, Phrase(R.string.netease_126_mail), listOf("126.com", "yeah.net"), takesOtherDomains = false, secret = Secret.Code,
                steps = NeteaseSteps, page = "https://mail.126.com",
            ),
            MailService(
                ProviderKind.ExmailQq, Phrase(R.string.tencent_exmail),
                steps = listOf(
                    Step(R.string.on_the_website_turn_on_imap),
                    Step(R.string.secure_sign_in_off_enter_the),
                    Step(R.string.secure_sign_in_on_generate_a),
                ),
                note = R.string.if_these_settings_are_missing_ask,
                page = "https://exmail.qq.com",
            ),
            MailService(
                ProviderKind.AliyunQiye, Phrase(R.string.alibaba_mail), secret = Secret.ClientPassword,
                steps = listOf(
                    Step(R.string.on_the_website_open_settings_account),
                    Step(R.string.turn_on_the_third_party_client),
                    Step(R.string.paste_the_16_character_password_here),
                ),
                note = R.string.if_its_missing_ask_your_administrator,
                page = "https://qiye.aliyun.com",
            ),
            MailService(
                ProviderKind.Feishu, Phrase(R.string.feishu_mail), secret = Secret.AppPassword,
                steps = listOf(
                    Step(R.string.open_feishu_on_a_computer_click),
                    Step(R.string.generate_a_password_under_third_party),
                    Step(R.string.enter_the_password_here),
                ),
                note = R.string.only_feishu_on_a_computer_can,
            ),
            MailService(
                ProviderKind.Yahoo, Phrase.of("Yahoo"), listOf("yahoo.com", "ymail.com", "rocketmail.com"), secret = Secret.AppPassword,
                steps = listOf(
                    Step(R.string.open_the_security_page_of_your),
                    Step(R.string.under_external_connections_create_an_app),
                    Step(R.string.paste_the_password_here),
                ),
                note = R.string.some_accounts_dont_have_this_option,
                page = "https://login.yahoo.com/account/security",
            ),
            MailService(
                ProviderKind.Zoho, Phrase.of("Zoho"), listOf("zoho.com", "zohomail.com"),
                steps = listOf(
                    Step(R.string.turn_on_imap_access_in_the),
                    Step(R.string.two_step_verification_off_enter_your),
                    Step(R.string.two_step_verification_on_generate_an),
                ),
                page = "https://www.zoho.com/mail/help/imap-access.html",
            ),
            MailService(
                ProviderKind.Fastmail, Phrase.of("Fastmail"), listOf("fastmail.com", "fastmail.fm"), secret = Secret.AppPassword,
                steps = listOf(
                    Step(R.string.open_privacy_security_in_the_fastmail),
                    Step(R.string.under_connected_apps_api_tokens_create),
                    Step(R.string.paste_the_16_character_password_here),
                ),
                note = R.string.fastmails_basic_plan_doesnt_support_other,
                page = "https://app.fastmail.com/settings/security/integrations",
            ),
        )

        /** Any other mailbox: its servers are looked for, or filled in by hand. */
        val Other = MailService(ProviderKind.CustomImap, Phrase(R.string.other_mailbox))

        fun of(kind: ProviderKind): MailService = all.firstOrNull { it.kind == kind } ?: Other

        /** The service that hands out addresses on [domain]. */
        fun owning(domain: String): MailService? = all.firstOrNull { domain in it.domains }
    }
}

/** The servers of a mailbox at this service. */
val ProviderPreset.servers: ServerConfig
    get() = ServerConfig(imapHost = imapHost, imapPort = imapPort, imapTls = imapTls, smtpHost = smtpHost, smtpPort = smtpPort, smtpTls = smtpTls, needsImapId = needsImapId)

/** Signs in on the service's web page, with an account the service knows this app by. */
val ProviderPreset.signsInOnWeb: Boolean get() = authMethod == AuthMethod.Oauth || oauthConfigured

/** How many days of mail are kept on the phone; `null` for all of it. */
data class MailRange(val days: Int?) {
    val title: Phrase
        get() = when (days) {
            null -> Phrase(R.string.all)
            30 -> Phrase(R.string.last_30_days)
            90 -> Phrase(R.string.last_3_months)
            365 -> Phrase(R.string.last_year)
            else -> Phrase.counted(R.plurals.last_days, days)
        }

    /** For a segmented control. */
    val shortTitle: Phrase
        get() = when (days) {
            null -> Phrase(R.string.all)
            90 -> Phrase(R.string.text_3_months)
            365 -> Phrase(R.string.text_1_year)
            else -> Phrase.counted(R.plurals.days, days)
        }

    companion object {
        /** The ones to choose from; one saved on another device stays a choice. */
        fun choices(saved: Int?): List<MailRange> =
            (listOfNotNull(30, 90, 365, saved?.takeIf { it > 0 }).distinct().sorted() + null).map(::MailRange)
    }
}
