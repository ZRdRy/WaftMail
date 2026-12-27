package app.waftmail.features.accounts

import androidx.annotation.StringRes
import app.waftmail.R
import app.waftmail.core.WebDavSetup

/** The drives the mailboxes' set-up can be kept on. */
enum class WebDavDrive(
    @StringRes val title: Int,
    /** The address of the folder, where it is the same for everyone. */
    val folder: String,
    val folderPrompt: String,
    @StringRes val userPrompt: Int,
    @StringRes val passwordLabel: Int,
    /** What has to be done on the drive first. */
    @StringRes val preparation: Int,
    val guide: String?,
) {
    Nutstore(
        R.string.nutstore, "https://dav.jianguoyun.com/dav/WaftMail/", "https://dav.example.com/WaftMail/", R.string.nutstore_sign_in_email, R.string.app_password_3,
        R.string.first_create_a_folder_named_waftmail, "https://help.jianguoyun.com/?p=2064",
    ),
    Synology(
        R.string.synology_nas, "", "https://nas.example.com:5006/WaftMail/", R.string.dsm_username, R.string.password,
        R.string.first_install_webdav_server_on_the,
        "https://kb.synology.com/zh-cn/DSM/tutorial/How_to_access_files_on_Synology_NAS_with_WebDAV",
    ),
    Other(
        R.string.other, "", "https://dav.example.com/WaftMail/", R.string.cloud_drive_username, R.string.app_password_3,
        R.string.first_create_a_folder_only_you, null,
    ),
}

/** What connecting to a drive asks for. */
data class WebDavForm(
    val drive: WebDavDrive = WebDavDrive.Nutstore,
    val folder: String = drive.folder,
    val user: String = "",
    val password: String = "",
    /** Seals the set-up. Every device needs the same one. */
    val passphrase: String = "",
) {
    /** The first field that still needs something. */
    val missingField: EntryField?
        get() = when {
            address.isEmpty() -> EntryField.Folder
            user.isBlank() -> EntryField.User
            password.isEmpty() -> EntryField.WebPassword
            passphrase.codePointCount(0, passphrase.length) < SHORTEST_PASSPHRASE || passphrase == password -> EntryField.Passphrase
            else -> null
        }

    /** Something was typed that a careless swipe should not throw away. */
    val hasInput: Boolean get() = user.isNotEmpty() || password.isNotEmpty() || passphrase.isNotEmpty()

    /** The folder's address. Nobody types "https://" by hand. */
    val address: String get() = folder.trim().let { if (it.isEmpty() || "://" in it) it else "https://$it" }

    /** The address of the new drive replaces the one of the last, but not one that was typed. */
    fun on(drive: WebDavDrive) = copy(drive = drive, folder = if (folder.isEmpty() || folder == this.drive.folder) drive.folder else folder)

    /** [certificate]: the fingerprint of the one the user trusts. */
    fun setup(certificate: String?) = WebDavSetup(url = address, username = user.trim(), password = password, passphrase = passphrase, certificate = certificate)

    companion object {
        const val SHORTEST_PASSPHRASE = 12
    }
}
