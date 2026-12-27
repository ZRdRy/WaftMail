package app.waftmail.features.accounts

import app.waftmail.R
import app.waftmail.core.CoreError
import app.waftmail.core.WebDavVersion
import app.waftmail.features.accounts.ConnectionIssue.Remedy
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** Connecting to the drive that keeps the set-up of the mailboxes, and what comes from it. */
class BackupRulesTest {
    private fun issue(words: String, address: String = "", isConnected: Boolean = false) =
        ConnectionIssue.readWebDav(CoreError(words), address, isConnected, isOffline = false)

    @Test fun aDriveBringsItsAddress() {
        val form = WebDavForm()
        assertEquals(WebDavDrive.Nutstore.folder, form.address)
        val home = form.on(WebDavDrive.Synology)
        assertEquals("", home.address)
        val typed = home.copy(folder = "nas.local:5006/WaftMail/")
        assertEquals("https://nas.local:5006/WaftMail/", typed.address)
        assertEquals("nas.local:5006/WaftMail/", typed.on(WebDavDrive.Nutstore).folder)
    }

    @Test fun theSyncPasswordIsLongAndNotTheDrivesOwn() {
        val form = WebDavForm(user = "yuan", password = "a long enough one")
        assertEquals(EntryField.User, WebDavForm().missingField)
        assertEquals(EntryField.WebPassword, form.copy(password = "").missingField)
        for (passphrase in listOf("too short", form.password)) assertEquals(EntryField.Passphrase, form.copy(passphrase = passphrase).missingField)
        val whole = form.copy(passphrase = "wind in the willows")
        assertNull(whole.missingField)
        assertEquals("5f2c", whole.setup("5f2c").certificate)
    }

    @Test fun aDeviceAtHomeIsKnownByItsAddress() {
        val addresses = mapOf(
            "https://nas.local:5006/" to true, "https://192.168.1.4/dav" to true, "https://172.20.0.2/" to true, "https://10.0.0.2/" to true,
            "https://nas/dav" to true, "https://172.40.0.2/" to false, "https://dav.example.com/" to false,
        )
        for ((address, isAtHome) in addresses) assertEquals(address, isAtHome, HomeNetwork.hasAddress(address))
    }

    @Test fun aDeviceAtHomeNeedsTheLocalNetwork() {
        val words = "无法连接 WebDAV，请检查地址和网络"
        assertEquals(Remedy.OpenSettings, issue(words, "https://nas.local:5006/WaftMail/").remedy)
        assertNull(issue(words, "https://dav.example.com/WaftMail/").remedy)
        assertEquals(Remedy.OpenSettings, ConnectionIssue.NotAllowed.remedy)
    }

    /** The page of a connected drive has no field for a new password, so it has to say where one goes. */
    @Test fun aChangedPasswordOfTheDriveHasAWayOut() {
        val words = "WebDAV 登录失败或没有文件夹权限"
        val folder = WebDavDrive.Nutstore.folder
        assertEquals(Phrase(R.string.the_password_may_have_changed_turn), issue(words, folder, isConnected = true).advice)
        assertEquals(Phrase(R.string.this_needs_an_app_password_made), issue(words, folder).advice)
    }

    @Test fun whatTheDriveSaysIsToldApart() {
        val titles = listOf(
            "WebDAV 登录失败或没有文件夹权限", "WebDAV 文件夹不存在，请先在网盘中创建", "这个地址未提供可用的 WebDAV 文件夹",
            "同步密码错误或 WebDAV 文件已损坏", "恢复密钥格式无效", "未找到邮箱凭据备份", "WebDAV 预览已过期，请重新预览", "另一台设备正在更新此备份",
            "WebDAV 上的配置已更新，请重新预览", "无法读取这台设备的证书，请检查地址和网络",
        ).map { issue(it).title }
        assertEquals(titles, titles.distinct())
        assertNotEquals(ConnectionIssue.NotAllowed.title, titles.last())
    }

    @Test fun twoVersionsOfAMailboxShowWhatIsNotTheSame() {
        val here = WebDavVersion("予安", "工作", "", "#0D9488", "予安")
        val there = here.copy(group = "远山", color = "#0d9488", signature = "")
        assertEquals(listOf(Difference(R.string.group, null), Difference(R.string.signature, "予安")), here.differences(there))
        assertEquals(listOf(Difference(R.string.group, "远山"), Difference(R.string.signature, null)), there.differences(here))
        // Without another one, what it has.
        assertEquals(listOf(R.string.name, R.string.from, R.string.signature), here.differences(null).map { it.label })
    }

    @Test fun theRecoveryKeyIsFoundAmongOtherWords() {
        val key = "wv1-" + "demo".repeat(10) + "abc"
        for (words in listOf(key, " $key\n", "Waft: $key.")) assertEquals(key, RecoveryKey.within(words))
        assertEquals("something else", RecoveryKey.within(" something else "))
    }
}
