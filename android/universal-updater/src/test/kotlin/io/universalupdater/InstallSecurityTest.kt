package io.universalupdater

import android.content.pm.PackageInstaller
import io.universalupdater.install.ApkInstaller
import io.universalupdater.model.InstallOutcome
import io.universalupdater.model.UpdaterErrorKind
import io.universalupdater.model.UpdaterException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.security.MessageDigest

class InstallSecurityTest {

    @get:Rule
    val tempFolder = TemporaryFolder()

    @Test
    fun rejectsMissingSizeMismatchAndTamperedArtifacts() {
        val missing = tempFolder.root.resolve("missing.apk")
        val missingErr = runCatching {
            ApkInstaller.validateArtifactIntegrity(missing, 4L, "00".repeat(32))
        }.exceptionOrNull() as? UpdaterException
        assertEquals(UpdaterErrorKind.INTEGRITY, missingErr?.kind)

        val valid = tempFolder.newFile("app.apk")
        val bytes = "synthetic-apk-payload".toByteArray()
        valid.writeBytes(bytes)
        val validSha = sha256Hex(bytes)

        // Passes when exact size + SHA-256 match
        ApkInstaller.validateArtifactIntegrity(valid, bytes.size.toLong(), validSha)

        val sizeErr = runCatching {
            ApkInstaller.validateArtifactIntegrity(valid, bytes.size.toLong() + 1L, validSha)
        }.exceptionOrNull() as? UpdaterException
        assertEquals(UpdaterErrorKind.INTEGRITY, sizeErr?.kind)

        val hashErr = runCatching {
            ApkInstaller.validateArtifactIntegrity(valid, bytes.size.toLong(), "f".repeat(64))
        }.exceptionOrNull() as? UpdaterException
        assertEquals(UpdaterErrorKind.INTEGRITY, hashErr?.kind)
    }

    @Test
    fun rejectsPackageIdentityMismatch() {
        ApkInstaller.validateArchiveIdentity("com.example.app", "com.example.app")

        val mismatch = runCatching {
            ApkInstaller.validateArchiveIdentity("com.example.app", "com.attacker.app")
        }.exceptionOrNull() as? UpdaterException
        assertEquals(UpdaterErrorKind.INSTALL_REJECTED, mismatch?.kind)

        val blank = runCatching {
            ApkInstaller.validateArchiveIdentity("com.example.app", "")
        }.exceptionOrNull() as? UpdaterException
        assertEquals(UpdaterErrorKind.INSTALL_REJECTED, blank?.kind)
    }

    @Test
    fun mapsPackageInstallerStatusesIncludingUserCancellation() {
        val pending = ApkInstaller.mapInstallStatus("s1", 42, PackageInstaller.STATUS_PENDING_USER_ACTION, null)
        assertTrue(pending is InstallOutcome.PendingUserAction)

        val success = ApkInstaller.mapInstallStatus("s1", 42, PackageInstaller.STATUS_SUCCESS, null)
        assertTrue(success is InstallOutcome.Success)

        val cancelled = ApkInstaller.mapInstallStatus("s1", 42, PackageInstaller.STATUS_FAILURE_ABORTED, "user declined")
        assertTrue(cancelled is InstallOutcome.Cancelled)
        assertEquals("user declined", (cancelled as InstallOutcome.Cancelled).reason)

        val failed = ApkInstaller.mapInstallStatus("s1", 42, PackageInstaller.STATUS_FAILURE_INVALID, "invalid apk")
        assertTrue(failed is InstallOutcome.Failure)
        assertEquals(PackageInstaller.STATUS_FAILURE_INVALID, (failed as InstallOutcome.Failure).statusCode)
    }

    private fun sha256Hex(bytes: ByteArray): String =
        MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
}
