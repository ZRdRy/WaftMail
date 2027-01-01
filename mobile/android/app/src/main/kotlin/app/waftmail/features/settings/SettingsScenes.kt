package app.waftmail.features.settings

import app.waftmail.core.SaveAiConfigRequest
import app.waftmail.core.SaveDecisionConfigRequest
import app.waftmail.core.SaveTranslationConfigRequest
import app.waftmail.features.settings.services.AiService
import app.waftmail.stores.Route
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.system.NotificationAccess

/** Opens a page of the settings the way it looks in use, for pictures and tests. */
object SettingsScenes {
    private val pages = mapOf(
        "settings" to SettingsPage.Root, "general" to SettingsPage.General, "notifications" to SettingsPage.Notifications, "denied" to SettingsPage.Notifications,
        "swipeset" to SettingsPage.Swipes, "lock" to SettingsPage.Lock, "reading" to SettingsPage.Reading, "senders" to SettingsPage.ImageSenders,
        "writing" to SettingsPage.Writing, "trans" to SettingsPage.Translation, "aiset" to SettingsPage.Ai, "ai-reply" to SettingsPage.AiReply,
        "todoset" to SettingsPage.Todos, "contacts" to SettingsPage.Contacts, "shortcuts" to SettingsPage.Shortcuts, "about" to SettingsPage.About,
        "notes" to SettingsPage.About, "order" to SettingsPage.AccountOrder,
    )

    suspend fun show(name: String): Boolean {
        val page = pages[name] ?: return false
        when (page) {
            SettingsPage.Root, SettingsPage.Ai, SettingsPage.Todos -> setUpAi()
            SettingsPage.Notifications -> NotificationAccess.pretended = if (name == "denied") NotificationAccess.Denied else NotificationAccess.Allowed
            SettingsPage.Lock -> app.prefs.lock = true
            SettingsPage.Reading, SettingsPage.ImageSenders ->
                for (sender in listOf("letters@lumen.example", "hello@focuswell.example", "news@island-coffee.example")) app.core.allowImageSender(sender)
            SettingsPage.Writing -> app.prefs.defaultFrom = app.accounts.lastOrNull { it.serverConfig.receiveOnly != true && !app.isLockedOut(it) }?.id
            SettingsPage.Translation -> app.core.saveTranslationConfig(SaveTranslationConfigRequest("bing", "", "manual", "", "global", "", ""))
            else -> {}
        }
        app.router.show(listOf(Route.Settings(SettingsPage.Root), Route.Settings(page)).distinct())
        if (name == "notes") app.router.present(SheetRoute.ReleaseNotes)
        return true
    }

    /** Both models, with keys that open nothing. */
    private suspend fun setUpAi() {
        val service = AiService.all[0]
        app.core.saveAiConfig(SaveAiConfigRequest(true, service.id, service.address, service.model, autoAnalyzePhishing = true, apiKey = "sample-key"))
        app.core.saveDecisionConfig(
            SaveDecisionConfigRequest(true, "jev", "", "", "systemone", reply = true, categories = true, sendCheck = true, phishing = true, apiKey = "sample-key"),
        )
    }
}
