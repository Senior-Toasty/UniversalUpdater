package io.universalupdater.storage

import android.content.Context
import android.content.SharedPreferences
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Build
import android.os.StatFs
import androidx.security.crypto.EncryptedSharedPreferences
import androidx.security.crypto.MasterKey
import java.io.File

/**
 * Manages app-private directories, `StatFs` free-space checks, ABI detection,
 * connectivity hints, and durable anti-replay persistence.
 */
class AndroidStorage(private val context: Context) {
    /** Root app-private directory for updater data. */
    val rootDir: File by lazy {
        File(context.filesDir, "universal_updater").apply { mkdirs() }
    }

    /** Directory where Rust writes partial downloads, `.part.meta`, and `.sessions`. */
    val downloadsDir: File by lazy {
        File(rootDir, "downloads").apply { mkdirs() }
    }

    /** Directory exposed strictly through `UpdaterFileProvider` for verified APK handoff. */
    val verifiedDir: File by lazy {
        File(rootDir, "verified").apply { mkdirs() }
    }

    /** Returns approximate free bytes on the filesystem backing [downloadsDir]. */
    fun availableStorageBytes(): Long? = runCatching {
        val target = downloadsDir.takeIf { it.exists() } ?: context.filesDir
        StatFs(target.absolutePath).availableBytes
    }.getOrNull()

    /** Best-effort check reporting whether the device currently lacks network capability. */
    fun isOffline(): Boolean = runCatching {
        val cm = context.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
            ?: return@runCatching false
        val network = cm.activeNetwork ?: return@runCatching true
        val caps = cm.getNetworkCapabilities(network) ?: return@runCatching true
        !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
    }.getOrDefault(false)

    /** Returns the device's primary Android ABI mapped for the Rust core. */
    fun primaryArchitecture(): String {
        val abi = Build.SUPPORTED_ABIS.firstOrNull() ?: "arm64-v8a"
        return when (abi.lowercase()) {
            "arm64-v8a" -> "arm64"
            "armeabi-v7a" -> "armv7"
            "x86_64" -> "x86_64"
            "x86" -> "x86"
            else -> abi
        }
    }

    /** Opens encrypted preferences for anti-replay state (falling back to MODE_PRIVATE if Keystore fails). */
    fun antiReplayPreferences(): SharedPreferences =
        runCatching {
            val masterKey = MasterKey.Builder(context)
                .setKeyScheme(MasterKey.KeyScheme.AES256_GCM)
                .build()
            EncryptedSharedPreferences.create(
                context,
                ANTI_REPLAY_PREFS_NAME,
                masterKey,
                EncryptedSharedPreferences.PrefKeyEncryptionScheme.AES256_SIV,
                EncryptedSharedPreferences.PrefValueEncryptionScheme.AES256_GCM,
            )
        }.getOrElse {
            context.getSharedPreferences(ANTI_REPLAY_FALLBACK_PREFS_NAME, Context.MODE_PRIVATE)
        }

    fun readAntiReplayJson(): String? =
        antiReplayPreferences().getString(KEY_ANTI_REPLAY_JSON, null)

    fun saveAntiReplayJson(rawJson: String) {
        antiReplayPreferences().edit().putString(KEY_ANTI_REPLAY_JSON, rawJson).apply()
    }

    /** Copies a verified artifact into [verifiedDir] so FileProvider never exposes temp/session files. */
    fun stageVerifiedArtifact(source: File, safeFilename: String): File {
        require(!safeFilename.contains('/') && !safeFilename.contains('\\') && !safeFilename.contains("..")) {
            "unsafe verified artifact filename: $safeFilename"
        }
        val dest = File(verifiedDir, safeFilename)
        if (source.canonicalPath != dest.canonicalPath) {
            source.copyTo(dest, overwrite = true)
            dest.setExecutable(false, false)
        }
        return dest
    }

    /** Returns `true` only if [file] resolves strictly inside [rootDir]. */
    fun isInsideUpdaterStorage(file: File): Boolean = runCatching {
        val rootCanonical = rootDir.canonicalPath + File.separator
        file.canonicalPath.startsWith(rootCanonical)
    }.getOrDefault(false)

    companion object {
        private const val ANTI_REPLAY_PREFS_NAME = "universal_updater_anti_replay_enc"
        private const val ANTI_REPLAY_FALLBACK_PREFS_NAME = "universal_updater_anti_replay"
        private const val KEY_ANTI_REPLAY_JSON = "anti_replay_state_json"
    }
}
