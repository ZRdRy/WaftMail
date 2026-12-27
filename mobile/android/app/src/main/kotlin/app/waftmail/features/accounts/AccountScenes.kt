package app.waftmail.features.accounts

import app.waftmail.BuildConfig
import app.waftmail.core.ProviderKind
import app.waftmail.core.SyncReviewItem
import app.waftmail.stores.AddMailboxStart
import app.waftmail.stores.Route
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app

/**
 * Opens one state of the pages about mailboxes, for a picture or a test. What is typed on the way there is
 * filled in by the pages themselves, once they are open.
 */
object AccountScenes {
    /** The scene that was asked for last, until its page has taken it. */
    private var wanted: String? = null

    suspend fun show(name: String): Boolean {
        if (!BuildConfig.HAS_DEMO) return false
        val router = app.router
        val settings = Route.Settings(SettingsPage.Root)
        wanted = name
        when (name) {
            "welcome" -> {
                for (account in app.accounts) runCatching { app.core.removeAccount(account.id) }
                app.reload()
            }
            "add", "add-search", "add-other", "add-signin", "conn", "conn-done" -> router.present(SheetRoute.AddMailbox(AddMailboxStart.Providers))
            "add-form" -> router.present(SheetRoute.AddMailbox(AddMailboxStart.Provider(ProviderKind.Qq)))
            "add-web" -> router.present(SheetRoute.AddMailbox(AddMailboxStart.Provider(ProviderKind.Outlook)))
            "fix" -> router.present(SheetRoute.FixAccount("qq"))
            "fix-web" -> router.present(SheetRoute.FixAccount("work"))
            "acctset", "acctset-review" -> router.show(listOf(settings, Route.Account("qq")))
            "acctset-web" -> router.show(listOf(settings, Route.Account("work")))
            "backup" -> {
                router.show(listOf(settings, Route.Settings(SettingsPage.Backup)))
                runCatching { connectDrive() }
            }
            "backup-start", "backup-form", "backup-conflict", "backup-certificate", "backup-network" ->
                router.show(listOf(settings, Route.Settings(SettingsPage.Backup)))
            else -> {
                wanted = null
                return false
            }
        }
        return true
    }

    fun arrange(model: AddMailboxModel) = take { model.show(it) }

    /** Returns whether the form is open, if there was a scene for it. */
    fun arrange(model: BackupModel): Boolean? = take { model.show(it) }

    private fun <T> take(show: (String) -> T): T? = wanted?.let {
        wanted = null
        show(it)
    }

    /** The fictional mailbox never loses its connection, so it has no operations to look at. */
    fun reviewItems(accountId: String): List<SyncReviewItem>? = if (wanted != "acctset-review") null else listOf(
        SyncReviewItem("move", accountId, "七月的读书会改到周六", "archive", "移动结果未核实。请先检查原文件夹和目标文件夹，再处理这条操作。", retryable = false),
        SyncReviewItem("star", accountId, "", "star", "邮件标记多次提交失败：远端操作超时", retryable = true),
    )

    /** The set-up of the mailboxes is on the drive, and so is the login of one of them. */
    private suspend fun connectDrive() {
        val preview = app.core.previewWebDav(BackupModel.Sample.setup(null))
        app.core.confirmWebDav(preview.token, emptyMap())
        val token = app.core.prepareWebDavPasswords(listOf("me"), null).token ?: return
        app.core.confirmWebDavPasswords(token)
    }
}
