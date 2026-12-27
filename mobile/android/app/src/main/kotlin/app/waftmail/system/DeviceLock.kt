package app.waftmail.system

import android.app.KeyguardManager
import android.content.pm.PackageManager
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricManager.Authenticators.BIOMETRIC_WEAK
import android.hardware.biometrics.BiometricManager.Authenticators.DEVICE_CREDENTIAL
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.CancellationSignal
import androidx.annotation.ChecksSdkIntAtLeast
import app.waftmail.stores.app
import kotlin.coroutines.resume
import kotlinx.coroutines.suspendCancellableCoroutine

/** Asks whoever holds the phone to show that it is theirs, the way the phone itself does. */
object DeviceLock {
    /** How the phone recognises its owner. The code or pattern of the lock screen always does as well. */
    enum class Kind { Fingerprint, Face, Either, ScreenLock, None }

    /** Before Android 13, only a ban on pictures of any kind keeps an app out of the list of recent ones. */
    @get:ChecksSdkIntAtLeast(api = 33)
    val leavesScreenshots get() = Build.VERSION.SDK_INT >= 33

    /** The user may change it in the settings of the system at any time. */
    val kind: Kind
        get() {
            val manager = app.context.getSystemService(BiometricManager::class.java)
            val hasBiometrics = if (Build.VERSION.SDK_INT >= 30) manager.canAuthenticate(BIOMETRIC_WEAK) else @Suppress("DEPRECATION") manager.canAuthenticate()
            if (hasBiometrics != BiometricManager.BIOMETRIC_SUCCESS) {
                return if (app.context.getSystemService(KeyguardManager::class.java).isDeviceSecure) Kind.ScreenLock else Kind.None
            }
            val features = app.context.packageManager
            val hasFinger = features.hasSystemFeature(PackageManager.FEATURE_FINGERPRINT)
            val hasFace = features.hasSystemFeature(PackageManager.FEATURE_FACE)
            return if (hasFinger == hasFace) Kind.Either else if (hasFace) Kind.Face else Kind.Fingerprint
        }

    /** [reason] is what the system says above its question. Once the phone has no lock any more there is nothing to ask for. */
    suspend fun ask(reason: String): Boolean {
        if (kind == Kind.None) return true
        val activity = app.activity ?: return false
        val prompt = BiometricPrompt.Builder(activity).setTitle(reason).setConfirmationRequired(false).apply {
            if (Build.VERSION.SDK_INT >= 30) setAllowedAuthenticators(BIOMETRIC_WEAK or DEVICE_CREDENTIAL) else @Suppress("DEPRECATION") setDeviceCredentialAllowed(true)
        }.build()
        return suspendCancellableCoroutine { answer ->
            val stop = CancellationSignal()
            answer.invokeOnCancellation { stop.cancel() }
            prompt.authenticate(stop, activity.mainExecutor, object : BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) = answer.resume(true)

                // Also when the user closes it. A finger that is not known is no answer yet.
                override fun onAuthenticationError(code: Int, words: CharSequence) = answer.resume(false)
            })
        }
    }
}
