package io.universalupdater.install

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInfo
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import io.universalupdater.UniversalUpdater
import io.universalupdater.model.InstallOutcome
import io.universalupdater.model.UpdaterErrorKind
import io.universalupdater.model.UpdaterException
import io.universalupdater.model.VerifiedArtifact
import io.universalupdater.storage.AndroidStorage
import java.io.File
import java.io.FileInputStream
import java.security.MessageDigest

/**
 * Authorized Android APK installation handoff using the official [PackageInstaller.Session] API.
 *
 * Security guarantees:
 * - Requires a [VerifiedArtifact] produced by the Rust core (SHA-256 + signed manifest).
 * - Confirms the artifact resides strictly inside app-private updater storage.
 * - Verifies APK package identity and signing certificate compatibility against the installed app.
 * - Never silently installs APKs, never uses root, hidden APIs, or accessibility automation.
 */
class ApkInstaller(
    private val context: Context,
    private val storage: AndroidStorage,
    private val verifyCertificateMatch: Boolean = true,
) {
    /** Returns `true` if the host app is permitted to request unknown-source package installs. */
    fun canRequestPackageInstalls(): Boolean =
        context.packageManager.canRequestPackageInstalls()

    /** Builds the system intent allowing the user to grant "Install unknown apps" permission. */
    fun createUnknownSourcesSettingsIntent(): Intent =
        Intent(
            Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
            Uri.parse("package:${context.packageName}"),
        ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

    /**
     * Validates [artifact] and opens an authorized [PackageInstaller.Session].
     *
     * The system confirmation dialog is delivered asynchronously via [InstallResultReceiver].
     */
    fun beginInstallation(artifact: VerifiedArtifact): InstallOutcome {
        if (!canRequestPackageInstalls()) {
            throw UpdaterException(
                kind = UpdaterErrorKind.INSTALL_PERMISSION_REQUIRED,
                message = "unknown-source package installation permission is not granted",
            )
        }

        val sourceFile = File(artifact.path)
        validateArtifactFile(sourceFile, artifact, storage)
        val stagedFile = storage.stageVerifiedArtifact(sourceFile, artifact.filename)

        val pm = context.packageManager
        val archiveInfo = readArchivePackageInfo(pm, stagedFile.absolutePath)
            ?: throw UpdaterException(
                kind = UpdaterErrorKind.INSTALL_REJECTED,
                message = "unable to parse APK archive metadata",
            )

        validateArchiveIdentity(
            expectedPackageName = context.packageName,
            archivePackageName = archiveInfo.packageName,
        )

        if (verifyCertificateMatch) {
            val installedCerts = readInstalledCertDigests(pm, context.packageName)
            val archiveCerts = readArchiveCertDigests(archiveInfo)
            if (installedCerts.isEmpty() || archiveCerts.isEmpty()) {
                throw UpdaterException(
                    kind = UpdaterErrorKind.INSTALL_REJECTED,
                    message = "unable to verify APK signing certificates against installed application",
                )
            }
            if (installedCerts.intersect(archiveCerts).isEmpty()) {
                throw UpdaterException(
                    kind = UpdaterErrorKind.INSTALL_REJECTED,
                    message = "APK signing certificate does not match the installed application",
                )
            }
        }

        val packageInstaller = pm.packageInstaller
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
            setAppPackageName(context.packageName)
            setSize(stagedFile.length())
        }

        val androidSessionId = packageInstaller.createSession(params)
        val session = packageInstaller.openSession(androidSessionId)
        try {
            FileInputStream(stagedFile).use { input ->
                session.openWrite(artifact.filename, 0, stagedFile.length()).use { output ->
                    input.copyTo(output)
                    session.fsync(output)
                }
            }

            val callbackIntent = Intent(context, InstallResultReceiver::class.java).apply {
                putExtra(InstallResultReceiver.EXTRA_UPDATER_SESSION_ID, artifact.sessionId)
                putExtra(InstallResultReceiver.EXTRA_ANDROID_SESSION_ID, androidSessionId)
            }
            val pendingFlags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE
            } else {
                PendingIntent.FLAG_UPDATE_CURRENT
            }
            val pendingIntent = PendingIntent.getBroadcast(
                context,
                androidSessionId,
                callbackIntent,
                pendingFlags,
            )
            session.commit(pendingIntent.intentSender)
        } catch (t: Throwable) {
            session.abandon()
            throw UpdaterException(
                kind = UpdaterErrorKind.INSTALL_REJECTED,
                message = "failed to commit PackageInstaller session: ${t.message}",
                cause = t,
            )
        } finally {
            session.close()
        }

        return InstallOutcome.PendingUserAction(
            sessionId = artifact.sessionId,
            androidSessionId = androidSessionId,
        )
    }

    @Suppress("DEPRECATION")
    private fun readArchivePackageInfo(pm: PackageManager, apkPath: String): PackageInfo? =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            pm.getPackageArchiveInfo(
                apkPath,
                PackageManager.PackageInfoFlags.of(PackageManager.GET_SIGNING_CERTIFICATES.toLong()),
            )
        } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            pm.getPackageArchiveInfo(apkPath, PackageManager.GET_SIGNING_CERTIFICATES)
        } else {
            pm.getPackageArchiveInfo(apkPath, PackageManager.GET_SIGNATURES)
        }

    @Suppress("DEPRECATION")
    private fun readInstalledCertDigests(pm: PackageManager, pkg: String): Set<String> =
        runCatching {
            val info = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                pm.getPackageInfo(
                    pkg,
                    PackageManager.PackageInfoFlags.of(PackageManager.GET_SIGNING_CERTIFICATES.toLong()),
                )
            } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                pm.getPackageInfo(pkg, PackageManager.GET_SIGNING_CERTIFICATES)
            } else {
                pm.getPackageInfo(pkg, PackageManager.GET_SIGNATURES)
            }
            readArchiveCertDigests(info)
        }.getOrDefault(emptySet())

    @Suppress("DEPRECATION")
    private fun readArchiveCertDigests(info: PackageInfo): Set<String> {
        val sigBytes: List<ByteArray> = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            val signingInfo = info.signingInfo ?: return emptySet()
            val sigs = if (signingInfo.hasMultipleSigners()) {
                signingInfo.apkContentsSigners
            } else {
                signingInfo.signingCertificateHistory
            }
            sigs.map { it.toByteArray() }
        } else {
            info.signatures?.map { it.toByteArray() } ?: emptyList()
        }
        return sigBytes.map(::sha256Hex).toSet()
    }

    private fun sha256Hex(bytes: ByteArray): String {
        val digest = MessageDigest.getInstance("SHA-256").digest(bytes)
        return digest.joinToString("") { "%02x".format(it) }
    }

    companion object {
        /** Validates artifact location, size, and SHA-256 digest before install handoff. */
        fun validateArtifactFile(file: File, artifact: VerifiedArtifact, storage: AndroidStorage) {
            if (!storage.isInsideUpdaterStorage(file)) {
                throw UpdaterException(
                    kind = UpdaterErrorKind.SECURITY,
                    message = "refusing to install artifact outside app-private updater storage",
                )
            }
            validateArtifactIntegrity(file, artifact.size, artifact.sha256)
        }

        /** Pure artifact file existence, size, and SHA-256 verifier (unit-testable on JVM). */
        fun validateArtifactIntegrity(file: File, expectedSize: Long, expectedSha256: String) {
            if (!file.exists() || !file.isFile) {
                throw UpdaterException(
                    kind = UpdaterErrorKind.INTEGRITY,
                    message = "verified artifact file is missing",
                )
            }
            if (file.length() != expectedSize) {
                throw UpdaterException(
                    kind = UpdaterErrorKind.INTEGRITY,
                    message = "artifact size mismatch before install handoff",
                )
            }
            val digest = MessageDigest.getInstance("SHA-256")
            FileInputStream(file).use { input ->
                val buf = ByteArray(64 * 1024)
                while (true) {
                    val read = input.read(buf)
                    if (read <= 0) break
                    digest.update(buf, 0, read)
                }
            }
            val actualHex = digest.digest().joinToString("") { "%02x".format(it) }
            if (!actualHex.equals(expectedSha256, ignoreCase = false)) {
                throw UpdaterException(
                    kind = UpdaterErrorKind.INTEGRITY,
                    message = "artifact SHA-256 mismatch before install handoff",
                )
            }
        }

        /** Pure package-name guard (unit-testable on JVM). */
        fun validateArchiveIdentity(expectedPackageName: String, archivePackageName: String?) {
            if (archivePackageName.isNullOrBlank() || archivePackageName != expectedPackageName) {
                throw UpdaterException(
                    kind = UpdaterErrorKind.INSTALL_REJECTED,
                    message = "APK package name '$archivePackageName' does not match '$expectedPackageName'",
                )
            }
        }

        /** Pure status mapper translating [PackageInstaller] status codes into [InstallOutcome]. */
        fun mapInstallStatus(
            sessionId: String,
            androidSessionId: Int,
            status: Int,
            statusMessage: String?,
        ): InstallOutcome = when (status) {
            PackageInstaller.STATUS_PENDING_USER_ACTION ->
                InstallOutcome.PendingUserAction(sessionId, androidSessionId)

            PackageInstaller.STATUS_SUCCESS ->
                InstallOutcome.Success(sessionId)

            PackageInstaller.STATUS_FAILURE_ABORTED ->
                InstallOutcome.Cancelled(
                    sessionId,
                    statusMessage ?: "installation cancelled by user",
                )

            else ->
                InstallOutcome.Failure(
                    sessionId,
                    statusMessage ?: "installation failed (status=$status)",
                    status,
                )
        }
    }
}

/**
 * Receives asynchronous status callbacks from Android's [PackageInstaller] and
 * notifies the active [UniversalUpdater] instance.
 */
class InstallResultReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val updaterSessionId = intent.getStringExtra(EXTRA_UPDATER_SESSION_ID) ?: return
        val androidSessionId = intent.getIntExtra(EXTRA_ANDROID_SESSION_ID, -1)
        val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)
        val statusMessage = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE)

        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            @Suppress("DEPRECATION")
            val confirmIntent = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
            } else {
                intent.getParcelableExtra(Intent.EXTRA_INTENT)
            }
            if (confirmIntent != null) {
                confirmIntent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                runCatching { context.startActivity(confirmIntent) }
            }
            return
        }

        val outcome = ApkInstaller.mapInstallStatus(
            sessionId = updaterSessionId,
            androidSessionId = androidSessionId,
            status = status,
            statusMessage = statusMessage,
        )
        UniversalUpdater.getInitializedOrNull()?.reportInstallOutcome(outcome)
    }

    companion object {
        const val EXTRA_UPDATER_SESSION_ID = "io.universalupdater.extra.UPDATER_SESSION_ID"
        const val EXTRA_ANDROID_SESSION_ID = "io.universalupdater.extra.ANDROID_SESSION_ID"
    }
}
