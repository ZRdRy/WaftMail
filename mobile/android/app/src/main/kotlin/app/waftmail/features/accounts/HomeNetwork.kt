package app.waftmail.features.accounts

import android.Manifest
import android.os.Build
import app.waftmail.system.Permission
import java.net.URI

/** The network the user is in, at home or at work. */
object HomeNetwork {
    /** Whether a server's name or address is that of a device there. */
    fun hasHost(host: String): Boolean {
        val name = host.trim().lowercase()
        if (name.isEmpty()) return false
        if (name.endsWith(".local") || '.' !in name) return true
        val parts = name.split('.').mapNotNull(String::toIntOrNull)
        if (parts.size != 4) return false
        return parts[0] == 10 || parts[0] == 192 && parts[1] == 168 || parts[0] == 172 && parts[1] in 16..31
    }

    /** The same for a web address. */
    fun hasAddress(address: String): Boolean = hasHost(host(address))

    fun host(address: String): String = runCatching { URI(address.trim()).host }.getOrNull().orEmpty()

    /** Whether Waft may talk to [host]. Since Android 17 the user has to agree before an app reaches a device nearby. */
    suspend fun mayReach(host: String): Boolean = Build.VERSION.SDK_INT < 37 || !hasHost(host) || Permission.ask(Manifest.permission.ACCESS_LOCAL_NETWORK)
}
