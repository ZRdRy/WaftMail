package app.waftmail.features.compose.keyboard

import android.content.pm.PackageManager
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.features.compose.ai.Polish.Sign
import app.waftmail.features.compose.message.ComposeModel
import app.waftmail.features.compose.message.filesSize
import app.waftmail.features.compose.page.Sources
import app.waftmail.stores.app
import app.waftmail.ui.Haptic
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.plural
import app.waftmail.ui.str

/** Everything that can go along: a photo taken now, one of the latest, any other, or a file. */
@Composable
internal fun AttachmentPanel(model: ComposeModel, sources: Sources) {
    val hasCamera = remember { app.context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY) }

    @Composable
    fun Camera() = Source(str(R.string.take_photo), R.drawable.ic_photo_camera, sources.takePhoto)

    @Composable
    fun Library() = Source(str(R.string.photo_library), R.drawable.ic_image, sources.pickPhotos)

    @Composable
    fun Files() = Source(str(R.string.file), R.drawable.ic_folder, sources.pickFiles)

    @Composable
    fun WideFiles(columns: Int) = PanelWideCell(str(R.string.file), str(R.string.from_the_files_app), R.drawable.ic_folder, Modifier.columns(columns)) {
        Haptic.tick()
        sources.pickFiles()
    }

    val stack = List(if (hasCamera) 2 else 1) { PanelRow(1f) }.toTypedArray()
    if (PhotoGrid.isThere) {
        if (isPanelWide) PanelGrid(2, PanelRow(1f)) {
            PanelGrid(1, *stack, PanelRow(1f), PanelRow(18.dp)) {
                if (hasCamera) Camera()
                Library()
                Files()
                Total(model)
            }
            PhotoGrid(model)
        } else PanelGrid(4, PanelRow(1f), PanelRow(58.dp), PanelRow(18.dp)) {
            PanelGrid(1, *stack) {
                if (hasCamera) Camera()
                Library()
            }
            PhotoGrid(model, Modifier.columns(3))
            WideFiles(4)
            Total(model, Modifier.columns(4))
        }
    } else if (isPanelWide) {
        PanelGrid(if (hasCamera) 3 else 2, PanelRow(1f), PanelRow(18.dp)) {
            if (hasCamera) Camera()
            Library()
            Files()
            Total(model, Modifier.columns(3))
        }
    } else {
        PanelGrid(if (hasCamera) 2 else 1, PanelRow(1f), PanelRow(58.dp), PanelRow(18.dp)) {
            if (hasCamera) Camera()
            Library()
            WideFiles(2)
            Total(model, Modifier.columns(2))
        }
    }
}

@Composable
private fun Source(name: String, icon: Int, open: () -> Unit) = PanelCell(name, Sign.Picture(icon)) {
    Haptic.tick()
    open()
}

@Composable
private fun Total(model: ComposeModel, modifier: Modifier = Modifier) = Box(modifier.fillMaxSize(), Alignment.Center) {
    val count = model.files.size
    val words = if (count == 0) str(R.string.attachments_can_total_up_to_20) else plural(R.plurals.files_mb_of_20_mb, count, count, "%.1f".format(model.filesSize / 1_048_576.0))
    Text(words, size = 13.sp, color = colors.ink3, lines = 1)
}
