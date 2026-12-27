package app.waftmail.features.compose.keyboard

import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.PixelFormat
import android.net.Uri
import android.os.Build
import android.os.ext.SdkExtensions
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.widget.photopicker.EmbeddedPhotoPickerClient
import android.widget.photopicker.EmbeddedPhotoPickerFeatureInfo
import android.widget.photopicker.EmbeddedPhotoPickerProviderFactory
import android.widget.photopicker.EmbeddedPhotoPickerSession
import androidx.annotation.RequiresExtension
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import app.waftmail.features.compose.message.ComposeModel
import app.waftmail.features.compose.message.attachPhotos
import app.waftmail.features.compose.message.detach
import app.waftmail.stores.app
import app.waftmail.ui.Haptic
import app.waftmail.ui.LocalIsCovered
import app.waftmail.ui.colors

/** The latest photos, right in the panel. The grid is the system's own: the app only gets to see what is chosen in it. */
object PhotoGrid {
    /** It came to phones with Android 14, with an update of their photo picker. Where that fails, the panel does without it. */
    var isThere by mutableStateOf(
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE && SdkExtensions.getExtensionVersion(Build.VERSION_CODES.UPSIDE_DOWN_CAKE) >= 15 &&
            app.context.packageManager.queryIntentServices(Intent("com.android.photopicker.core.embedded.EmbeddedService.BIND"), PackageManager.MATCH_SYSTEM_ONLY).isNotEmpty(),
    )
        internal set

    /** Only for where it [isThere]. */
    @SuppressLint("NewApi")
    @Composable
    internal operator fun invoke(model: ComposeModel, modifier: Modifier = Modifier) {
        val isDark = colors.isDark
        val isCovered = LocalIsCovered.current
        val photos = model.files.mapNotNull { it.photo }
        val ground = panelGround.compositeOver(panelsGround).toArgb()
        Box(modifier.fillMaxSize().clip(RoundedCornerShape(16.dp)).background(panelGround)) {
            // Nothing can round its corners, so they stay clear of the round ones.
            AndroidView({ PhotoView(it, model, isDark) }, Modifier.fillMaxSize().padding(6.dp), onRelease = PhotoView::leave) {
                it.isDark = isDark
                it.ground = ground
                it.photos = photos
                it.isCovered = isCovered
            }
        }
    }
}

/** Shows what the photo picker draws, and hears what is chosen there. The update that brought it is one of Android 14, so all of that is there. */
@SuppressLint("NewApi")
@RequiresExtension(Build.VERSION_CODES.UPSIDE_DOWN_CAKE, 15)
private class PhotoView(context: Context, private val model: ComposeModel, isDark: Boolean) : SurfaceView(context), EmbeddedPhotoPickerClient {
    private var session: EmbeddedPhotoPickerSession? = null
    var isDark = isDark
        set(value) {
            if (value == field) return
            field = value
            leave()
            open()
        }

    /** The colour between the photos. Where the grid lies behind the app's window there would be none. */
    var ground = 0
        set(value) {
            if (value == field) return
            field = value
            fill()
        }

    /** The photos in the message. One that was taken out of it is not chosen any more. */
    var photos = emptyList<String>()
        set(value) {
            val gone = field - value.toSet()
            field = value
            if (gone.isNotEmpty()) session?.requestRevokeUriPermission(gone.map(Uri::parse))
        }

    /** Its own window lies in front of the app's, or it would not feel the finger. Then nothing in the app could cover it. */
    var isCovered = false
        set(value) {
            if (value == field) return
            field = value
            setZOrderOnTop(!value)
        }

    init {
        setZOrderOnTop(true)
        holder.setFormat(PixelFormat.RGBX_8888)
        holder.addCallback(object : SurfaceHolder.Callback {
            override fun surfaceCreated(holder: SurfaceHolder) = Unit
            override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = fill()
            override fun surfaceDestroyed(holder: SurfaceHolder) = Unit
        })
    }

    private fun fill() {
        if (!holder.surface.isValid) return
        val canvas = holder.lockCanvas() ?: return
        canvas.drawColor(ground)
        holder.unlockCanvasAndPost(canvas)
    }

    override fun onSizeChanged(width: Int, height: Int, oldWidth: Int, oldHeight: Int) {
        super.onSizeChanged(width, height, oldWidth, oldHeight)
        session?.notifyResized(width, height) ?: post(::open)
    }

    private fun open() {
        val display = display ?: return
        if (width == 0 || height == 0 || session != null) return
        val look = EmbeddedPhotoPickerFeatureInfo.Builder()
            .setThemeNightMode(if (isDark) Configuration.UI_MODE_NIGHT_YES else Configuration.UI_MODE_NIGHT_NO)
            .setPreSelectedUris(model.files.mapNotNull { it.photo?.let(Uri::parse) })
            .build()
        val token = hostToken ?: return
        runCatching { EmbeddedPhotoPickerProviderFactory.create(context).openSession(token, display.displayId, width, height, look, context.mainExecutor, this) }
            .onFailure(::onSessionError)
    }

    fun leave() {
        session?.close()
        session = null
    }

    override fun onSessionOpened(session: EmbeddedPhotoPickerSession) {
        if (!isAttachedToWindow) return session.close()
        this.session = session
        setChildSurfacePackage(session.surfacePackage)
    }

    override fun onSessionError(error: Throwable) {
        leave()
        PhotoGrid.isThere = false
    }

    override fun onUriPermissionGranted(addresses: List<Uri>) {
        val known = model.files.mapTo(HashSet()) { it.photo }
        model.attachPhotos(addresses.filter { it.toString() !in known })
    }

    override fun onUriPermissionRevoked(addresses: List<Uri>) {
        val left = addresses.mapTo(HashSet(), Uri::toString)
        model.files.filter { it.photo in left }.forEach(model::detach)
    }

    override fun onSelectionComplete() = Haptic.tick()
}
