package app.waftmail.features.accounts

import androidx.annotation.StringRes
import androidx.compose.runtime.Immutable
import app.waftmail.R
import app.waftmail.core.CoreError
import app.waftmail.core.CoreText

/** What kept a mailbox from connecting, in plain words, with what to do about it. */
@Immutable
data class ConnectionIssue(
    val title: Phrase,
    val advice: Phrase,
    /** The mail code's own words, for whoever has to look further. */
    val detail: String? = null,
    val remedy: Remedy? = null,
    /** The servers may be wrong: their fields should be open. */
    val concernsServers: Boolean = false,
) {
    /** What the button on it does. */
    sealed interface Remedy {
        data object ReceiveOnly : Remedy
        data object SignInWithMicrosoft : Remedy
        data object SearchAgain : Remedy
        data object EditServers : Remedy
        data object ChooseAnother : Remedy
        data class RenewLogin(val accountId: String, val isOnWeb: Boolean) : Remedy
        data class ShowMailbox(val accountId: String) : Remedy

        /** The app's page in the system's settings. */
        data object OpenSettings : Remedy
    }

    companion object {
        private fun of(@StringRes title: Int, @StringRes advice: Int, detail: String? = null, remedy: Remedy? = null, concernsServers: Boolean = false) =
            ConnectionIssue(Phrase(title), Phrase(advice), detail, remedy, concernsServers)

        /** The words of the mail code are the advice. */
        private fun of(@StringRes title: Int, advice: String, concernsServers: Boolean = false) =
            ConnectionIssue(Phrase(title), Phrase.of(advice), concernsServers = concernsServers)

        /** The user does not let Waft reach the devices around the phone. */
        val NotAllowed = of(
            R.string.waft_isnt_allowed_to_access_nearby, R.string.its_on_your_own_network_allow, remedy = Remedy.OpenSettings,
        )

        /**
         * Reads the mail code's message. [secret] is what the user filled in; [isAtHome]: the server is in
         * the user's own network.
         */
        fun read(error: Throwable, secret: Secret, isOffline: Boolean, isAtHome: Boolean = false): ConnectionIssue = with(Report(error)) {
            when {
                isOffline -> of(R.string.this_device_is_offline, R.string.connect_to_the_internet_and_tap)
                says(" 已通过，但 ") -> of(
                    R.string.receives_mail_but_cant_send,
                    if (says("AUTH", "(535)", "(534)")) {
                        R.string.the_incoming_server_accepted_the_sign
                    } else {
                        R.string.the_incoming_server_accepted_the_sign_2
                    },
                    shown, Remedy.ReceiveOnly, concernsServers = true,
                )
                says("Microsoft 浏览器授权") -> of(R.string.this_mailbox_signs_in_with_microsoft, R.string.its_hosted_by_microsoft_so_a, shown, Remedy.SignInWithMicrosoft)
                says("APP_PASSWORD_REQUIRED") ->
                    of(R.string.this_mailbox_needs_an_app_password, R.string.your_account_password_doesnt_work_here, shown)
                says(": EXPIRED") -> of(R.string.this_password_has_expired, R.string.set_a_new_password_on_your, shown)
                says("拒绝了密码或授权码", "LOGIN_NO", "登录被拒绝", "未接受登录", "AUTH 535", "(535)") -> of(secret.refused, secret.refusedAdvice, shown)
                says("UNAVAILABLE", ": LIMIT", ": INUSE", "SERVERBUG") ->
                    of(R.string.the_mail_server_isnt_accepting_sign, R.string.there_may_have_been_too_many, shown)
                says("证书", "certificate", "Certificate") ->
                    of(R.string.theres_a_problem_with_the_servers, R.string.it_has_expired_belongs_to_a, shown, concernsServers = true)
                says("SMTP 发信服务", "220 欢迎码", "请填写有效的") -> of(R.string.wrong_server_or_port, shown, concernsServers = true)
                says("超时", "无法连接", "握手", "DNS", "未解析到地址", ": IO", "验证失败", "error sending request") -> of(
                    R.string.cant_reach_the_mail_server,
                    if (isAtHome) {
                        R.string.this_device_has_to_be_on
                    } else {
                        R.string.check_your_network_and_the_server
                    },
                    shown, Remedy.OpenSettings.takeIf { isAtHome }, concernsServers = true,
                )
                else -> of(R.string.couldnt_connect, shown)
            }
        }

        /** Reads why signing in on the web page of a mail service did not work. */
        fun readWebSignIn(error: Throwable, isOffline: Boolean): ConnectionIssue = with(Report(error)) {
            when {
                isOffline -> of(R.string.this_device_is_offline, R.string.connect_to_the_internet_and_try)
                says("授权超时") -> of(R.string.the_sign_in_page_timed_out, R.string.sign_in_has_to_be_finished)
                says("授权未完成") -> of(R.string.permission_not_granted, R.string.agree_to_let_waft_send_and)
                says("离线访问权限") -> of(R.string.a_permission_is_missing, R.string.allow_waft_ongoing_access_to_your)
                says("请在浏览器中选择原邮箱") -> of(R.string.you_signed_in_to_a_different, shown)
                says("的收件箱", "Gmail 邮箱:", "未返回可用的邮箱地址") ->
                    of(R.string.cant_open_this_accounts_inbox, R.string.this_account_may_not_have_a, shown)
                else -> of(R.string.sign_in_didnt_work, R.string.please_try_again, shown)
            }
        }

        /**
         * Reads why the drive at [address] or the backup on it did not work. [isConnected]: it did before, so
         * what was filled in then has changed since.
         */
        fun readWebDav(error: Throwable, address: String = "", isConnected: Boolean = false, isOffline: Boolean): ConnectionIssue = with(Report(error)) {
            val isAtHome = HomeNetwork.hasAddress(address)
            when {
                isOffline -> of(R.string.this_device_is_offline, R.string.connect_to_the_internet_and_try_2)
                says("登录失败或没有文件夹权限") -> of(
                    R.string.the_cloud_drive_rejected_the_username,
                    when {
                        isConnected -> R.string.the_password_may_have_changed_turn
                        "jianguoyun.com" in address -> R.string.this_needs_an_app_password_made
                        else -> R.string.check_both_some_cloud_drives_need
                    },
                )
                says("文件夹不存在") -> of(R.string.folder_not_found_on_the_cloud, R.string.create_it_on_the_cloud_drive)
                says("未提供可用的 WebDAV 文件夹", "地址发生跳转", "WebDAV 地址无效", "请输入 HTTPS") -> of(R.string.this_address_isnt_a_webdav_folder, shown)
                says("无法读取这台设备的证书") || isAtHome && says("无法连接 WebDAV") -> of(
                    R.string.cant_reach_this_device, R.string.this_device_has_to_be_on_2, remedy = Remedy.OpenSettings,
                )
                says("无法连接 WebDAV") -> of(R.string.cant_reach_the_cloud_drive, R.string.check_the_address_and_your_network)
                says("同步密码错误") -> of(
                    R.string.wrong_sync_passphrase,
                    if (isConnected) {
                        R.string.the_sync_passphrase_may_have_been
                    } else {
                        R.string.this_folder_already_holds_a_backup
                    },
                )
                says("恢复密钥格式无效", "恢复密钥错误") -> of(R.string.wrong_recovery_key, R.string.it_starts_with_wv1_and_was)
                says("未找到邮箱凭据备份") -> of(R.string.no_sign_in_backup_on_the, R.string.first_turn_on_back_up_mailbox)
                says("预览已过期") -> of(R.string.that_took_too_long, R.string.the_preview_has_expired_just_start)
                says("请重新预览") -> of(R.string.something_just_changed, R.string.the_settings_on_this_device_or)
                says("另一台设备正在更新") -> of(R.string.another_device_is_updating_the_backup, R.string.try_again_once_its_done)
                else -> of(R.string.not_completed, shown)
            }
        }
    }
}

/** Something to settle before a connection can go on. Without an [issue], the form says it already. */
class Obstacle(val issue: ConnectionIssue?) : Exception()

/** What the mail code said, in its own words and in those of the reader. */
private class Report(error: Throwable) {
    private val words = (error as? CoreError)?.words ?: error.message.orEmpty()
    val shown: String = CoreText.localized(words)

    fun says(vararg parts: String): Boolean = parts.any { it in words }
}
