package kittoku.osc.preference

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

internal class StorageFailure : Exception("Android Keystore unavailable")

/** Android owns the non-exportable key. Rust owns record selection and migration. */
internal object Vault {
    private const val ALIAS = "osc.profiles.v1"
    private var cached: SecretKey? = null

    @Synchronized private fun key(create: Boolean): SecretKey {
        cached?.let { return it }
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        val result = store.getKey(ALIAS, null) as? SecretKey ?: run {
            check(create && !store.containsAlias(ALIAS))
            val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
            generator.init(KeyGenParameterSpec.Builder(ALIAS,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256).build())
            generator.generateKey()
        }
        cached = result
        return result
    }

    @JvmStatic fun seal(field: String, raw: ByteArray): String = try {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key(true))
        check(cipher.iv.size == 12)
        cipher.updateAAD(field.toByteArray())
        Base64.encodeToString(cipher.iv + cipher.doFinal(raw), Base64.NO_WRAP)
    } catch (_: Exception) {
        throw StorageFailure()
    } finally {
        raw.fill(0)
    }

    @JvmStatic fun open(field: String, value: String): ByteArray = try {
        val bytes = Base64.decode(value, Base64.NO_WRAP)
        require(bytes.size >= 28)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key(false), GCMParameterSpec(128, bytes, 0, 12))
        cipher.updateAAD(field.toByteArray())
        cipher.doFinal(bytes, 12, bytes.size - 12)
    } catch (_: Exception) {
        throw StorageFailure()
    }
}
