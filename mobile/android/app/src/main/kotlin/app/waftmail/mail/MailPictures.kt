package app.waftmail.mail

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.net.Uri
import android.util.LruCache
import android.webkit.WebResourceResponse
import app.waftmail.core.CoreClient
import app.waftmail.stores.Launch
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URI
import java.net.URL
import java.nio.ByteBuffer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Hands the pictures of a mail to its page: those attached to it, and those on the network once the
 * reader lets them load. The page itself has no way to the network.
 */
class MailPictures {
    @Volatile var mail: MailBody? = null

    /** The answer to anything the page asks for, on a thread of the web view. The picture itself comes when it is read. */
    fun answer(address: Uri): WebResourceResponse {
        if (!address.toString().startsWith(MailPage.PICTURES)) return WebResourceResponse("text/plain", null, 403, "Forbidden", emptyMap(), ByteArrayInputStream(ByteArray(0)))
        // Our script in the page may look at the colours, as it does in the dark.
        val headers = mapOf("Access-Control-Allow-Origin" to "*", "Cache-Control" to "no-store")
        return WebResourceResponse("image/png", null, 200, "OK", headers, Later { runBlocking { picture(address) } })
    }

    private suspend fun picture(address: Uri): ByteArray? {
        val mail = mail ?: return null
        val name = Uri.decode(address.encodedQuery ?: return null)
        if (address.path?.trim('/') == MailPage.ATTACHED) return mail.attachedPicture(name)?.let { Picture.read(it) }
        return if (mail.showsPictures) RemotePictures.picture(name) else null
    }

    /** Finds out what is in it once somebody reads it, on the thread that does. */
    private class Later(private val load: () -> ByteArray?) : InputStream() {
        private val bytes by lazy { ByteArrayInputStream(load() ?: throw IOException("no picture")) }

        override fun read() = bytes.read()
        override fun read(buffer: ByteArray, offset: Int, length: Int) = bytes.read(buffer, offset, length)
        override fun available() = bytes.available()
    }
}

/** A picture is looked at before the page gets it. */
object Picture {
    private const val MANY = 16_000_000L
    private const val SIDE = 2400

    /** What a web page can show. Others are turned into something that it can. */
    private val shown = setOf("image/png", "image/jpeg", "image/gif", "image/webp", "image/bmp", "image/x-ms-bmp", "image/x-ico", "image/avif")

    /**
     * Whatever a server calls it, only something the system knows as a picture goes to the page. One of
     * many megapixels is made smaller first.
     */
    fun read(data: ByteArray): ByteArray? {
        val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(data, 0, data.size, size)
        val type = size.outMimeType ?: return null
        if (size.outWidth <= 0 || size.outHeight <= 0) return null
        if (size.outWidth.toLong() * size.outHeight <= MANY && type in shown) return data
        return runCatching {
            val picture = ImageDecoder.decodeBitmap(ImageDecoder.createSource(ByteBuffer.wrap(data))) { decoder, info, _ ->
                decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                val share = SIDE.toFloat() / maxOf(info.size.width, info.size.height)
                if (share < 1) decoder.setTargetSize((info.size.width * share).toInt().coerceAtLeast(1), (info.size.height * share).toInt().coerceAtLeast(1))
            }
            val written = ByteArrayOutputStream()
            picture.compress(if (picture.hasAlpha()) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG, 85, written)
            picture.recycle()
            written.toByteArray()
        }.getOrNull()
    }
}

/**
 * Fetches pictures from the network without saying more than has to be said: no cookies, no referrer,
 * the same name for every reader, and nothing kept on the phone.
 */
object RemotePictures {
    private const val LARGEST = 16 shl 20
    private const val PATIENCE = 30_000
    private val kept = object : LruCache<String, ByteArray>(16 shl 20) {
        override fun sizeOf(key: String, value: ByteArray) = value.size
    }

    /** Names that lead to a device near the reader, or nowhere. */
    private val near = setOf("test", "example", "invalid", "localhost", "local", "internal", "lan", "home", "arpa")

    suspend fun picture(address: String): ByteArray? {
        if (Launch.isDemo) return MailContent.bytes(runCatching { CoreClient().demoPicture(address) }.getOrNull())
        val url = allowed(address) ?: return null
        kept[url]?.let { return it }
        val data = withTimeoutOrNull(PATIENCE.toLong()) { withContext(Dispatchers.IO) { runCatching { fetch(url) }.getOrNull() } } ?: return null
        return Picture.read(data)?.also { kept.put(url, it) }
    }

    /** For when memory runs short. */
    fun forget() = kept.evictAll()

    /** Follows a few redirects, each under the same rules. */
    private fun fetch(address: String): ByteArray? {
        var url = address
        repeat(6) {
            val connection = URL(url).openConnection() as HttpURLConnection
            try {
                connection.instanceFollowRedirects = false
                connection.useCaches = false
                connection.connectTimeout = PATIENCE / 2
                connection.readTimeout = PATIENCE
                connection.setRequestProperty("User-Agent", "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Mobile Safari/537.36")
                connection.setRequestProperty("Accept", "image/avif,image/webp,image/png,image/jpeg,image/gif;q=0.9,*/*;q=0.1")
                connection.setRequestProperty("Accept-Language", "*")
                when (connection.responseCode) {
                    200 -> return if (connection.contentLengthLong > LARGEST) null else connection.inputStream.use(::limited)
                    301, 302, 303, 307, 308 -> url = allowed(URL(URL(url), connection.getHeaderField("Location") ?: return null).toString()) ?: return null
                    else -> return null
                }
            } finally {
                connection.disconnect()
            }
        }
        return null
    }

    private fun limited(stream: InputStream): ByteArray? {
        val data = ByteArrayOutputStream(64 shl 10)
        val buffer = ByteArray(16 shl 10)
        while (true) {
            val count = stream.read(buffer)
            if (count < 0) return data.toByteArray()
            if (data.size() + count > LARGEST) return null
            data.write(buffer, 0, count)
        }
    }

    /**
     * Only encrypted, only without a name and password, and never an address that is not real or that
     * leads to a device near the reader: a number instead of a name, or a name of the home.
     */
    fun allowed(address: String): String? {
        val url = runCatching { URL(address.trim()) }.getOrNull() ?: return null
        val host = url.host.lowercase().trim('.')
        val end = host.substringAfterLast('.')
        if (url.userInfo != null || '.' !in host || ':' in host || end.none(Char::isLetter) || end in near) return null
        val scheme = if (url.protocol == "http" && url.port < 0) "https" else url.protocol
        if (scheme != "https") return null
        val port = if (url.port < 0) "" else ":${url.port}"
        // As written, but for what no server takes, such as a space.
        val rest = url.file.map { if (it.code in 33..126 && it !in "\"<>\\^`{|}") "$it" else Uri.encode("$it") }.joinToString("")
        return "https://$host$port$rest".takeIf { runCatching { URI(it) }.isSuccess }
    }
}
