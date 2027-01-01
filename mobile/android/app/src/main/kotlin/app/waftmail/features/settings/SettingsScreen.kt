package app.waftmail.features.settings

import androidx.compose.runtime.Composable
import app.waftmail.stores.SettingsPage

/** The pages of the settings, except the ones about a single mailbox and the backup. */
@Composable
fun SettingsScreen(page: SettingsPage) = when (page) {
    SettingsPage.Root -> SettingsRootPage()
    SettingsPage.General -> GeneralSettings()
    SettingsPage.Notifications -> NotificationSettings()
    SettingsPage.Swipes -> SwipeSettings()
    SettingsPage.Lock -> LockSettings()
    SettingsPage.Reading -> ReadingSettings()
    SettingsPage.ImageSenders -> ImageSendersPage()
    SettingsPage.Writing -> WritingSettings()
    SettingsPage.Translation -> TranslationSettings()
    SettingsPage.Ai -> AiSettings()
    SettingsPage.AiReply -> AiReplyPresetsPage()
    SettingsPage.Todos -> TodoSettings()
    SettingsPage.Contacts -> ContactsPage()
    SettingsPage.Shortcuts -> ShortcutsPage()
    SettingsPage.About -> AboutPage()
    SettingsPage.AccountOrder -> AccountOrderPage()
    SettingsPage.Backup -> Unit
}
