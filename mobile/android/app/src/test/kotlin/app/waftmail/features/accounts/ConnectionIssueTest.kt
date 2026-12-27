package app.waftmail.features.accounts

import app.waftmail.core.CoreError
import app.waftmail.features.accounts.ConnectionIssue.Remedy
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** What the words of the mail code and of the servers lead to. */
class ConnectionIssueTest {
    private fun issue(words: String, secret: Secret = Secret.Code, isOffline: Boolean = false, isAtHome: Boolean = false) =
        ConnectionIssue.read(CoreError(words), secret, isOffline, isAtHome)

    @Test fun aRefusedPasswordSaysWhichOneIsWanted() {
        for (words in listOf(
            "邮箱服务器拒绝了密码或授权码: AUTHENTICATIONFAILED", "IMAP 登录暂时失败: LOGIN_NO", "POP3 登录被拒绝，请检查密码或邮箱授权码",
            "SMTP 验证失败: permanent error (535): authentication failed",
        )) {
            assertEquals(words, Phrase(Secret.Code.refused), issue(words).title)
            assertEquals(words, Phrase(Secret.AppPassword.refusedAdvice), issue(words, Secret.AppPassword).advice)
            assertFalse(words, issue(words).concernsServers)
        }
    }

    @Test fun mailComesInButDoesNotGoOut() {
        val unreachable = issue("IMAP 已通过，但 SMTP smtp.studio.example 未解析到地址")
        val refused = issue("IMAP 已通过，但 SMTP 验证失败: permanent error (535): authentication failed")
        assertEquals(listOf(Remedy.ReceiveOnly, Remedy.ReceiveOnly), listOf(unreachable.remedy, refused.remedy))
        assertNotEquals(unreachable.advice, refused.advice)
    }

    @Test fun aServerOutOfReachMayBeTheWrongOne() {
        for (words in listOf(
            "IMAP 隐式 TLS 握手超时（192.0.2.1:993）", "SMTP smtp.studio.example 未解析到地址", "IMAP 登录暂时失败: IO", "POP3 TLS 握手超时",
        )) {
            assertTrue(words, issue(words).concernsServers)
            assertEquals(words, issue(words).detail)
        }
    }

    @Test fun aServerAtHomeNeedsTheLocalNetwork() {
        val words = "无法连接 IMAP 服务器 192.168.1.4:993"
        assertEquals(Remedy.OpenSettings, issue(words, isAtHome = true).remedy)
        assertNull(issue(words).remedy)
    }

    @Test fun aBadCertificateIsNotMistakenForABadConnection() {
        val expired = issue("IMAP 隐式 TLS 握手失败: invalid peer certificate: Expired")
        assertNotEquals(issue("IMAP 隐式 TLS 握手失败: connection reset").title, expired.title)
        assertEquals(issue("无法验证 IMAP 服务器的证书。请检查网络或联系邮箱管理员。").title, expired.title)
    }

    @Test fun eachObstacleHasItsOwnWayOut() {
        assertEquals(Remedy.SignInWithMicrosoft, issue("这个 Outlook 服务器需要 Microsoft 浏览器授权，请选择 Outlook 账号连接").remedy)
        val titles = listOf(
            "邮箱服务器拒绝了密码或授权码: APP_PASSWORD_REQUIRED", "邮箱服务器拒绝了密码或授权码: EXPIRED", "IMAP 登录暂时失败: UNAVAILABLE",
            "收信端口返回了 220 欢迎码，请核对 POP3 收信端口。", "数据库暂时不可用",
        ).map { issue(it).title }
        assertEquals(titles, titles.distinct())
    }

    @Test fun withoutANetworkNothingElseIsBlamed() {
        val offline = issue("邮箱服务器拒绝了密码或授权码: AUTHENTICATIONFAILED", isOffline = true)
        assertNotEquals(Phrase(Secret.Code.refused), offline.title)
        assertNull(offline.detail)
        assertNull(offline.remedy)
    }

    @Test fun theWebPageMayTakeTooLongOrSayNo() {
        val titles = listOf(
            "OAuth 授权超时（120 秒）", "授权未完成。请检查同意授权或组织的访问权限。",
            "邮箱服务未授予离线访问权限。请重新授权并允许 Waft 持续同步邮件。", "请在浏览器中选择原邮箱 yuan@studio.example 重新授权",
            "无法访问这个 Outlook 邮箱的收件箱: 403", "error sending request",
        ).map { ConnectionIssue.readWebSignIn(CoreError(it), isOffline = false).title }
        assertEquals(titles, titles.distinct())
    }
}
