package app.waftmail.features.compose

import app.waftmail.features.compose.keyboard.Keyboard.Panel
import app.waftmail.features.compose.message.ComposeModel
import app.waftmail.features.compose.message.ComposeModel.Phase
import app.waftmail.features.compose.message.send
import app.waftmail.features.compose.text.RichText
import app.waftmail.features.compose.text.end
import app.waftmail.stores.Composition
import app.waftmail.stores.Prefs
import app.waftmail.stores.Route
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.ThreadRef
import app.waftmail.stores.aiReply
import app.waftmail.stores.app
import kotlinx.coroutines.delay

/** The states of writing a message, for pictures and tests. */
object ComposeScenes {
    private val Panels = mapOf("tool-fmt" to Panel.Format, "tool-att" to Panel.Attachments, "tool-ai" to Panel.Ai, "tool-ins" to Panel.Insert)

    suspend fun show(name: String): Boolean {
        app.prefs.defaultFrom = app.accounts.firstOrNull { it.email.endsWith("@studio.example") }?.id
        when (name) {
            "compose" -> app.router.compose(Composition.New())
            "reply" -> {
                val thread = app.sample(Review) ?: return true
                app.router.push(Route.Letter(ThreadRef(thread.id)))
                delay(1_000)
                app.router.compose(Composition.Reply(thread.id))
            }
            in Panels -> {
                app.prefs.templates = Templates
                write("suli@studio.example", "周三的访谈", "苏黎：\n访谈的三个问题先发你，方便时看看。")?.keyboard?.open(Panels.getValue(name))
            }
            "ai" -> app.sample(Review)?.let { app.router.present(SheetRoute.AiReply(it.id, null)) }
            "draft" -> app.sample(Review)?.let {
                app.router.compose(Composition.AiReply(it.id, intent = app.aiReply.quickReplies.first(), tone = app.aiReply.tones.first()))
            }
            "check" -> write("chenhe@qichaun.example", "访谈结论", "陈禾：\n\n访谈结论整理好了，见附件。")?.send()
            "undo" -> write("chenhe@qichuan.example", "访谈结论", "陈禾：\n访谈结论整理好了，周五见。")?.send()
            "dock" -> {
                write("suli@studio.example", "周三的访谈", "苏黎：")
                app.router.back()
            }
            else -> return false
        }
        return true
    }

    /** Opens the page and writes, as somebody would. */
    private suspend fun write(address: String, subject: String, words: String): ComposeModel? {
        app.router.compose(Composition.New(to = listOf(address)))
        // What is written before the page is ready would be lost.
        while (ComposeDesk.current?.phase != Phase.Ready) delay(100)
        val model = ComposeDesk.current ?: return null
        delay(500)
        model.subject = subject
        val text = RichText.plain(words)
        model.editor.replace(text, text.end)
        delay(700)
        return model
    }

    private const val Review = "评审的材料"

    private val Templates = listOf(
        Prefs.Template(name = "跟进提醒", text = "你好：\n\n想跟进一下上次说的那件事，不知道有没有新的进展？\n\n方便时回复我即可。"),
        Prefs.Template(name = "会议邀请", text = "各位好：\n\n想约一个 30 分钟的会，议题是：\n\n时间：\n地点："),
        Prefs.Template(name = "感谢回复", text = "你好：\n\n谢谢你这么快回复，信息很完整，我这边先推进。"),
    )
}
