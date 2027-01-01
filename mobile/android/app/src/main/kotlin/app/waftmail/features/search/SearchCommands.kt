package app.waftmail.features.search

import androidx.annotation.DrawableRes
import app.waftmail.R
import app.waftmail.core.FolderRole
import app.waftmail.features.mailbox.name
import app.waftmail.stores.AddMailboxStart
import app.waftmail.stores.Composition
import app.waftmail.stores.MailList
import app.waftmail.stores.Route
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.icon
import app.waftmail.ui.text
import app.waftmail.ui.title

/**
 * A page or an action that searching finds too. [others]: more words for it, whatever the interface language
 * is. [run] is given the search it was found in.
 */
class SearchCommand(val id: String, val title: String, @param:DrawableRes val icon: Int, private val others: List<String>, val run: (from: Route) -> Unit) {
    private val terms by lazy { title.plain().let { listOf(it) + it.words() } + others.map(String::plain) }

    /** How well it fits a search, 0 best; `null` when one of the words does not. */
    private fun rank(words: List<String>): Int? {
        if (!words.all { word -> terms.any { fits(it, word) } }) return null
        val title = terms.first()
        val first = words.first()
        return when {
            title == first -> 0
            title.startsWith(first) -> 1
            first in title -> 2
            else -> 3
        }
    }

    companion object {
        /** The ones of [all] that every word of a search fits, best first. */
        fun matching(words: List<String>, all: List<SearchCommand>): List<SearchCommand> {
            // One letter fits half of them.
            val wanted = words.map(String::plain).filterNot { it.isEmpty() || it.length == 1 && it.isLatin }
            if (wanted.isEmpty()) return emptyList()
            return all.mapNotNull { command -> command.rank(wanted)?.let { command to it } }.sortedBy { it.second }.map { it.first }
        }

        /** Two letters must begin a word; anything longer, or Chinese, may stand anywhere. */
        private fun fits(term: String, word: String) = if (word.length < 3 && word.isLatin) term.startsWith(word) else word in term

        fun all(): List<SearchCommand> = buildList {
            fun add(id: String, title: String, icon: Int, vararg others: String, run: (Route) -> Unit) {
                add(SearchCommand(id, title, icon, others.asList(), run))
            }

            fun open(id: String, title: String, icon: Int, route: Route, vararg others: String) = add(id, title, icon, *others) { app.router.push(route, from = it) }

            fun list(role: FolderRole, vararg others: String) = open(role.id, text(role.title), role.icon, Route.Mails(MailList(role)), *others)

            fun settings(page: SettingsPage, name: String, vararg others: String) =
                open("settings.${page.name}", text(R.string.settings_2, name), R.drawable.ic_settings, Route.Settings(page), *others)

            add("flow", text(R.string.focus), R.drawable.ic_stacks, "清空", "待处理", "flow", "focus", "triage", "zfcl") { app.router.present(SheetRoute.Flow) }
            add("compose", text(R.string.compose_new_message), R.drawable.ic_edit_square, "写信", "撰写", "compose", "new mail", "write", "xxyj") {
                app.router.compose(Composition.New(from = app.scoped))
            }
            open("todos", text(R.string.to_dos_3), R.drawable.ic_checklist, Route.Todos, "任务", "to-do", "todo", "tasks", "dbsx")
            list(FolderRole.Starred, "标星", "重要", "starred", "xbyj")
            list(FolderRole.Snoozed, "提醒", "snoozed", "later", "shcl")
            list(FolderRole.Drafts, "drafts", "cgx")
            list(FolderRole.Sent, "发件箱", "sent", "yfs")
            list(FolderRole.Archive, "archive", "gdyj")
            list(FolderRole.Spam, "spam", "junk", "ljyj")
            list(FolderRole.Trash, "回收站", "已删除", "trash", "deleted", "fzl")
            for (folder in app.labels()) {
                open(folder.id, folder.name, R.drawable.ic_folder, Route.Mails(MailList(FolderRole.Label, folder.id)), "文件夹", "标签", "folder", "label")
            }
            if (app.accounts.size > 1) for (account in app.accounts) {
                add(account.id, text(R.string.switch_to, app.name(account)), R.drawable.ic_alternate_email, account.email, account.displayName, "切换账号", "switch account") {
                    app.scoped = account.id
                    app.router.close(it)
                }
            }
            open("settings", text(R.string.settings), R.drawable.ic_settings, Route.Settings(SettingsPage.Root), "偏好设置", "settings", "preferences", "options", "sz")
            settings(
                SettingsPage.General, text(R.string.general), "外观", "主题", "深色", "浅色", "语言", "列表", "密度", "预览", "已读", "归档", "general", "appearance", "theme", "dark", "language",
                "density", "preview",
            )
            settings(SettingsPage.Notifications, text(R.string.notifications), "提醒", "角标", "声音", "notifications", "badge")
            settings(SettingsPage.Swipes, text(R.string.swipe_actions), "左滑", "右滑", "手势", "swipe", "gestures")
            if (app.accounts.size > 1) settings(SettingsPage.AccountOrder, text(R.string.mailbox_order), "排序", "账号顺序", "mailbox order", "reorder", "sort")
            settings(
                SettingsPage.Reading, text(R.string.reading), "字号", "文字大小", "字体", "调暗", "隐私", "远程图片", "追踪", "reading", "text size", "font", "privacy", "images", "trackers",
            )
            settings(SettingsPage.Writing, text(R.string.compose_signatures), "撤销发送", "模板", "compose", "signature", "templates", "undo send")
            settings(SettingsPage.Translation, text(R.string.word_translation), "译文", "translation", "translate", "deepl")
            settings(SettingsPage.Ai, text(R.string.ai_security), "模型", "钓鱼", "密钥", "分拣", "决策模型", "复核", "model", "security", "phishing", "api key", "sorting")
            settings(SettingsPage.AiReply, text(R.string.ai_reply), "快捷回复", "语气", "quick replies", "tone")
            settings(SettingsPage.Todos, text(R.string.to_do_extraction), "提取规则", "to-do extraction")
            settings(SettingsPage.Contacts, text(R.string.contacts), "通讯录", "导入", "导出", "contacts", "address book", "csv")
            settings(SettingsPage.Backup, text(R.string.backup_sync), "恢复", "webdav", "backup", "sync", "restore")
            settings(SettingsPage.Lock, text(R.string.app_lock), "指纹", "面容", "密码", "fingerprint", "face", "lock", "passcode")
            settings(SettingsPage.Shortcuts, text(R.string.shortcuts), "键盘", "keyboard", "shortcuts")
            settings(SettingsPage.About, text(R.string.about), "版本", "更新", "about", "version", "update")
            add("addMailbox", text(R.string.add_account_2), R.drawable.ic_add, "账号", "登录", "add account", "sign in", "new account", "tjyx") {
                app.router.present(SheetRoute.AddMailbox(AddMailboxStart.Providers))
            }
        }
    }
}

private val String.isLatin get() = all { it < '\u0080' }
