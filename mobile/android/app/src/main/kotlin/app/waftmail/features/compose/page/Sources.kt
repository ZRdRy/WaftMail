package app.waftmail.features.compose.page

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia.ImageAndVideo
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import app.waftmail.R
import app.waftmail.features.compose.message.ComposeModel
import app.waftmail.features.compose.message.attach
import app.waftmail.features.compose.message.attachPhoto
import app.waftmail.features.compose.message.attachPhotos
import app.waftmail.stores.app
import app.waftmail.system.SharedFiles
import app.waftmail.ui.text
import java.io.File
import java.util.UUID

/** Where files come from. The panel they were asked for in is still there afterwards. */
class Sources(val takePhoto: () -> Unit, val pickPhotos: () -> Unit, val pickFiles: () -> Unit)

@Composable
fun rememberSources(model: ComposeModel): Sources {
    var photo by rememberSaveable { mutableStateOf("") }
    val camera = rememberLauncherForActivityResult(TakePhoto) { isTaken -> File(photo).let { if (isTaken) model.attachPhoto(it) else it.delete() } }
    val photos = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(), model::attachPhotos)
    val files = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { model.attach(it) }
    return remember(model) {
        Sources(
            takePhoto = {
                val file = File(SharedFiles.folder, "${UUID.randomUUID()}.jpg")
                photo = file.path
                camera.start(SharedFiles.address(file))
            },
            pickPhotos = { photos.start(PickVisualMediaRequest(ImageAndVideo)) },
            pickFiles = { files.start(arrayOf("*/*")) },
        )
    }
}

internal fun <T> ActivityResultLauncher<T>.start(input: T) = try {
    launch(input)
} catch (_: ActivityNotFoundException) {
    app.toasts.show(text(R.string.no_app_on_this_device_can), R.drawable.ic_error)
}

/** The camera of the phone, which puts the photo into a file of the app. That needs no permission. */
private object TakePhoto : ActivityResultContracts.TakePicture() {
    override fun createIntent(context: Context, input: Uri): Intent = super.createIntent(context, input).apply {
        clipData = ClipData.newRawUri(null, input)
        addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }
}
