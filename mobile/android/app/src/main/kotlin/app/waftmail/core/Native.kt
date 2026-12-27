package app.waftmail.core

import android.content.Context
import androidx.annotation.Keep

/**
 * The mail code (mobile/android/bridge), which the iPhone app has too. JSON goes in as UTF-8; answers
 * and events come back through [receive], on its own threads.
 */
@Keep
object Native {
    init {
        System.loadLibrary("waft")
    }

    /** Opens the mailbox. Returns `null`, or why it could not be opened, as JSON. */
    @JvmStatic external fun start(context: Context, options: ByteArray): ByteArray?

    /** Runs [method]; its answer arrives at [receive] under [id]. */
    @JvmStatic external fun call(id: Long, method: String, params: ByteArray)

    @JvmStatic fun receive(kind: Int, id: Long, json: ByteArray) = CoreBridge.receive(kind, id, json)
}
