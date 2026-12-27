package app.waftmail.stores

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.core.graphics.alpha
import androidx.core.graphics.get
import androidx.core.graphics.scale
import app.waftmail.core.Account
import app.waftmail.core.ProviderKind
import kotlin.math.abs
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The website icons of mailboxes on a domain of their own, asked for once while the app runs. */
object SiteIcons {
    /** [isSquare]: it covers its whole square, as the icon of an app does, and can fill a tile. The others stand on white. */
    class SiteIcon(val image: ImageBitmap, val isSquare: Boolean)

    private val icons = mutableStateMapOf<String, SiteIcon>()
    private val asked = HashSet<String>()

    fun of(email: String): SiteIcon? = domain(email)?.let { icons[it] }

    fun load(accounts: List<Account>) {
        for (account in accounts) {
            if (account.provider != ProviderKind.CustomImap) continue
            val domain = domain(account.email) ?: continue
            if (!asked.add(domain)) continue
            app.scope.launch {
                val png = runCatching { app.core.domainIcon(domain) }.getOrNull() ?: return@launch
                withContext(Dispatchers.Default) { BitmapFactory.decodeByteArray(png, 0, png.size)?.let { SiteIcon(it.asImageBitmap(), fillsSquare(it)) } }
                    ?.let { icons[domain] = it }
            }
        }
    }

    fun domain(email: String): String? {
        val at = email.lastIndexOf('@')
        if (at < 0) return null
        return email.substring(at + 1).trim().lowercase().removeSuffix(".").takeIf { '.' in it }
    }

    /** Whether nothing shines through in the middle of the sides. The corners may be round, but not all of it. */
    private fun fillsSquare(image: Bitmap): Boolean {
        if (abs(image.width - image.height) > 2) return false
        val side = 32
        val last = side - 1
        val small = image.scale(side, side)
        fun isOpaque(x: Int, y: Int) = small[x, y].alpha > 240
        return listOf(side * 3 / 8, side / 2, side * 5 / 8).all { isOpaque(it, 0) && isOpaque(it, last) && isOpaque(0, it) && isOpaque(last, it) }
    }
}
