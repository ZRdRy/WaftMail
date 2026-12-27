package app.waftmail.features.compose.page

import android.content.ClipDescription
import android.view.DragEvent
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draganddrop.DragAndDropEvent
import androidx.compose.ui.draganddrop.DragAndDropTarget
import androidx.compose.ui.draganddrop.toAndroidDragEvent
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.features.compose.message.ComposeModel
import app.waftmail.features.compose.message.ComposeModel.Phase
import app.waftmail.features.compose.message.attach
import app.waftmail.stores.app
import app.waftmail.ui.Haptic
import app.waftmail.ui.Icon
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.str

/** Files, photos and pictures that are dropped anywhere on the page go with the message. */
@Stable
class ComposeDrop(private val model: ComposeModel) : DragAndDropTarget {
    var isOver by mutableStateOf(false)
        private set

    /** Words are for the text and the fields. */
    fun takes(event: DragAndDropEvent): Boolean = model.phase == Phase.Ready && event.toAndroidDragEvent().clipDescription?.isFiles == true

    private val ClipDescription.isFiles get() = (0..<mimeTypeCount).any { !getMimeType(it).startsWith("text/") }

    override fun onEntered(event: DragAndDropEvent) {
        Haptic.tick()
        isOver = true
    }

    override fun onExited(event: DragAndDropEvent) {
        isOver = false
    }

    override fun onEnded(event: DragAndDropEvent) {
        isOver = false
    }

    override fun onDrop(event: DragAndDropEvent): Boolean {
        isOver = false
        return drop(event.toAndroidDragEvent())
    }

    private fun drop(event: DragEvent): Boolean {
        val clip = event.clipData ?: return false
        val files = (0..<clip.itemCount).mapNotNull { clip.getItemAt(it).uri }
        if (files.isEmpty()) return false
        // Another app lets go of its files only as long as this is held.
        val leave = app.activity?.requestDragAndDropPermissions(event)
        model.attach(files).invokeOnCompletion { leave?.release() }
        return true
    }
}

/** Says what happens to files that are held above the page. */
@Composable
internal fun DropSign(drop: ComposeDrop) {
    val shown by animateFloatAsState(if (drop.isOver) 1f else 0f, tween(if (drop.isOver) 150 else 200))
    if (shown == 0f) return
    val shape = RoundedCornerShape(26.dp)
    // High up, where the hand that brings them does not hide it.
    Box(
        Modifier.fillMaxSize().graphicsLayer { alpha = shown }.padding(8.dp).background(colors.brand.copy(alpha = 0.06f), shape).border(2.5.dp, colors.brand, shape).padding(top = 72.dp),
        Alignment.TopCenter,
    ) {
        Row(
            Modifier.background(colors.brand, CircleShape).heightIn(min = 44.dp).padding(horizontal = 18.dp),
            Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
        ) {
            Icon(R.drawable.ic_attach_file, size = 20.dp, tint = Color.White)
            Text(str(R.string.drop_to_attach), size = 16.sp, weight = Semibold, color = Color.White, lines = 1)
        }
    }
}
