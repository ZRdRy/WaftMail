package app.waftmail.features.reader

import android.text.format.Formatter
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.AttachmentInfo
import app.waftmail.core.ComposeRequest
import app.waftmail.core.MessageDetail
import app.waftmail.mail.FileViewer
import app.waftmail.mail.MailBody
import app.waftmail.mail.MailFiles
import app.waftmail.mail.Photo
import app.waftmail.mail.PhotoStore
import app.waftmail.mail.PhotoTile
import app.waftmail.mail.PhotoViewer
import app.waftmail.mail.dragsOut
import app.waftmail.mail.isPhoto
import app.waftmail.mail.photo
import app.waftmail.mail.tint
import app.waftmail.stores.Composition
import app.waftmail.stores.app
import app.waftmail.ui.Icon
import app.waftmail.ui.Medium
import app.waftmail.ui.Spinner
import app.waftmail.ui.Text
import app.waftmail.ui.TextButton
import app.waftmail.ui.colors
import app.waftmail.ui.displayName
import app.waftmail.ui.fileIcon
import app.waftmail.ui.plural
import app.waftmail.ui.pressable
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.str
import app.waftmail.ui.text

/** The files that came with a message, below its text: photos as a grid, the rest in rows. */
@Composable
fun AttachmentList(message: MessageDetail, mail: MailBody) {
    // Pictures that stand in the text are not listed again.
    val attachments = remember(message.attachments, mail.phase) {
        message.attachments.filter { !it.isInline || (mail.phase == MailBody.Phase.Ready && !mail.embeds(it)) }
    }
    if (attachments.isEmpty()) return
    val pictures = attachments.filter { it.isPhoto }
    val isAlbum = pictures.size > 1
    val files = if (isAlbum) attachments - pictures.toSet() else attachments
    Column(Modifier.fillMaxWidth()) {
        if (isAlbum) {
            val photos = remember(pictures) { pictures.map { it.photo() } }
            val sender = message.from.displayName
            OnScene("photos") { PhotoViewer.show(photos, 2, sender) }
            PhotoGrid(photos, Modifier.padding(top = 16.dp)) { PhotoViewer.show(photos, it, sender) }
            Heading(plural(R.plurals.photos_2, pictures.size, pictures.size, sizeOf(pictures)), pictures)
        }
        if (files.isEmpty()) return@Column
        Heading(plural(R.plurals.attachments_3, files.size, files.size), files)
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) { for (file in files) AttachmentRow(file, message) }
    }
}

@Composable
private fun Heading(title: String, all: List<AttachmentInfo>) = Row(
    Modifier.fillMaxWidth().padding(start = 2.dp, top = 18.dp, end = 2.dp, bottom = 8.dp), Arrangement.SpaceBetween, Alignment.CenterVertically,
) {
    Text(title, size = 13.5.sp, color = colors.ink3)
    TextButton(if (all.size > 1) str(R.string.save_all) else str(R.string.save), size = 14f) {
        if (all.size > 1 && all.all { it.isPhoto }) MailFiles.savePhotos(all) else MailFiles.save(all)
    }
}

@Composable
private fun sizeOf(attachments: List<AttachmentInfo>): String = Formatter.formatShortFileSize(app.context, attachments.sumOf { it.size })

@Composable
private fun AttachmentRow(attachment: AttachmentInfo, message: MessageDetail) {
    val isBusy = MailFiles.isBusy(attachment)
    val open = { MailFiles.open(attachment) { FileViewer.show(attachment, it, message.from.displayName) } }
    OnScene("pdf") { open() }
    val menu = rememberMenu {
        item(text(R.string.preview), R.drawable.ic_visibility, onClick = open)
        item(text(R.string.save_to_downloads), R.drawable.ic_download) { MailFiles.save(listOf(attachment)) }
        item(text(R.string.share), R.drawable.ic_share) { MailFiles.share(attachment) }
        item(text(R.string.forward_attachment), R.drawable.ic_forward) { forward(attachment, message) }
    }
    Row(
        menu.anchor.dragsOut(attachment).pressable(!isBusy, 0.98f, corner = 20.dp, onLongClick = menu::open, onClick = open).fillMaxWidth()
            .background(colors.wash, RoundedCornerShape(20.dp)).padding(start = 11.dp, top = 11.dp, end = 14.dp, bottom = 11.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        Box(Modifier.size(40.dp, 48.dp).background(attachment.tint, RoundedCornerShape(10.dp)), Alignment.Center) {
            Icon(fileIcon(attachment.filename, attachment.mimeType), size = 24.dp, tint = Color.White)
        }
        Column(Modifier.weight(1f)) {
            Text(MailFiles.name(attachment), size = 15.5.sp, weight = Medium, lines = 1, overflow = TextOverflow.MiddleEllipsis)
            Text(sizeOf(listOf(attachment)), size = 13.sp, color = colors.ink3)
        }
        if (isBusy) Spinner()
    }
}

/** A new message with this file only. */
private fun forward(attachment: AttachmentInfo, message: MessageDetail) {
    app.attempt {
        // They come in the order of the message, where several may have the same name.
        val file = app.core.forwardAttachments(message.id).getOrNull(message.attachments.indexOfFirst { it.id == attachment.id })
        app.router.compose(
            if (file == null) {
                Composition.Forward(message.threadId, message.id, message.isSpam)
            } else {
                Composition.Restored(ComposeRequest(message.accountId, emptyList(), emptyList(), emptyList(), attachment.filename, "", "", attachments = listOf(file)))
            },
        )
    }
}

/** The photos of a message, three to a row with the first one large; two or four are of one size. */
@Composable
private fun PhotoGrid(photos: List<Photo>, modifier: Modifier, open: (Int) -> Unit) {
    val columns = if (photos.size == 2 || photos.size == 4) 2 else 3
    Layout(
        {
            photos.forEachIndexed { index, photo ->
                val size = if (columns == 2) PhotoStore.Size.Medium else if (index == 0) PhotoStore.Size.Large else PhotoStore.Size.Small
                PhotoTile(photo, size, Modifier.then(photo.attachment?.let { Modifier.dragsOut(it) } ?: Modifier).pressable(scale = 1f) { open(index) }.semantics { contentDescription = photo.name })
            }
        },
        modifier.fillMaxWidth().clip(RoundedCornerShape(20.dp)),
    ) { tiles, constraints ->
        val gap = 4.dp.roundToPx()
        val side = (constraints.maxWidth - gap * (columns - 1)) / columns
        val rows = if (columns == 2) photos.size / 2 else maxOf(2, (photos.size + 5) / 3)
        val placed = tiles.mapIndexed { index, tile ->
            val length = if (columns == 3 && index == 0) side * 2 + gap else side
            tile.measure(Constraints.fixed(length, length))
        }
        layout(constraints.maxWidth, side * rows + gap * (rows - 1)) {
            placed.forEachIndexed { index, tile ->
                // The large one takes the places of four.
                val place = when {
                    columns == 2 || index == 0 -> index
                    index == 1 -> 2
                    index == 2 -> 5
                    else -> index + 3
                }
                tile.place(place % columns * (side + gap), place / columns * (side + gap))
            }
        }
    }
}
