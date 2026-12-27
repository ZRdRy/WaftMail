package app.waftmail.features.reader

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import app.waftmail.BuildConfig
import app.waftmail.core.FolderRole
import app.waftmail.core.ThreadQuery
import app.waftmail.stores.Route
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.ThreadRef
import app.waftmail.stores.app
import kotlinx.coroutines.delay

/** Does what somebody would do next, once a scene shows this part of the page. */
@Composable
internal fun OnScene(vararg names: String, act: () -> Unit) {
    if (!BuildConfig.HAS_DEMO) return
    LaunchedEffect(Unit) {
        if (ReaderScenes.current !in names) return@LaunchedEffect
        delay(700)
        act()
    }
}

/** The states of the reader for pictures and tests. */
object ReaderScenes {
    private val Subjects = mapOf(
        "review" to "评审的材料", "plan" to "Q1 发布计划", "lars" to "spring issue", "trans-in-mail" to "sign-in", "phish" to "24 小时后停用",
        "security" to "24 小时后停用", "dispatch" to "冷启动", "bill" to "12 月账单", "pdf" to "评审的材料", "photos" to "上周末的照片", "ask" to "评审的材料",
        "find" to "Q1 发布计划", "place" to "冷启动", "bilingual" to "sign-in", "bilingual-letter" to "spring issue",
    )

    var current = ""
        private set

    suspend fun show(name: String): Boolean {
        val thread = app.sample(Subjects[name] ?: return false) ?: return true
        current = name
        val order = app.core.threads(ThreadQuery(folderRole = FolderRole.Inbox)).map { it.id }
        val ref = ThreadRef(thread.id, thread.isSpam, order = order)
        app.router.push(Route.Letter(ref))
        if (name == "place") {
            // Somewhere further down.
            delay(2_000)
            val mail = Reading.of(ref).conversation.openBodies.lastOrNull() ?: return true
            mail.find("边缘缓存野外指南")
            mail.goTo(0)
        }
        if (name != "security" && name != "ask") return true
        val message = app.core.thread(thread.id, thread.isSpam)?.messages?.lastOrNull() ?: return true
        delay(700)
        app.router.present(if (name == "security") SheetRoute.Security(message) else SheetRoute.Ask(thread.id, message.id, message.snippet))
        return true
    }
}
