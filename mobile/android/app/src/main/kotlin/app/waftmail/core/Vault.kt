package app.waftmail.core

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import androidx.annotation.Keep
import java.io.File
import java.security.KeyStore
import java.security.MessageDigest
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Where the mail code keeps passwords, tokens and keys: each in a file of its own, sealed with a key
 * that never leaves the phone's key store. It can be used while the phone is locked, since mail is
 * fetched then too. The files are left out of backups: without that key they are worth nothing.
 */
@Keep
object Vault {
    private const val STORE = "AndroidKeyStore"
    private const val KEY = "waft.vault"
    private const val IV_LENGTH = 12

    private lateinit var folder: File

    fun open(context: Context) {
        folder = File(context.noBackupFilesDir, "vault")
    }

    @JvmStatic @Synchronized fun save(name: String, secret: ByteArray) {
        val cipher = cipher(name) { init(Cipher.ENCRYPT_MODE, key()) }
        val sealed = cipher.iv + cipher.doFinal(secret)
        folder.mkdirs()
        val file = file(name)
        val out = file.startWrite()
        try {
            out.write(sealed)
            file.finishWrite(out)
        } catch (error: Exception) {
            file.failWrite(out)
            throw error
        }
    }

    /**
     * `null` when nothing is kept under this name, or nothing that can ever be read again: some phones lose the
     * key with an update of the system. Any other failure is an error, and may pass.
     */
    @JvmStatic @Synchronized fun load(name: String): ByteArray? {
        val file = file(name)
        if (!file.baseFile.exists()) return null
        val sealed = file.readFully()
        val cipher = cipher(name) { init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, sealed, 0, IV_LENGTH)) }
        return try {
            cipher.doFinal(sealed, IV_LENGTH, sealed.size - IV_LENGTH)
        } catch (_: AEADBadTagException) {
            null
        }
    }

    /** Returns whether there was one. */
    @JvmStatic @Synchronized fun delete(name: String): Boolean {
        val file = file(name)
        val existed = file.baseFile.exists()
        file.delete()
        return existed
    }

    /** The name is sealed in, so that one secret cannot take the place of another. */
    private inline fun cipher(name: String, init: Cipher.() -> Unit): Cipher =
        Cipher.getInstance("AES/GCM/NoPadding").apply {
            init()
            updateAAD(name.toByteArray())
        }

    private fun file(name: String): AtomicFile {
        val hash = MessageDigest.getInstance("SHA-256").digest(name.toByteArray())
        return AtomicFile(File(folder, hash.joinToString("") { "%02x".format(it) }))
    }

    private fun key(): SecretKey {
        val store = KeyStore.getInstance(STORE).apply { load(null) }
        (store.getKey(KEY, null) as SecretKey?)?.let { return it }
        val spec = KeyGenParameterSpec.Builder(KEY, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE).apply { init(spec) }.generateKey()
    }
}
