package io.universalupdater

import io.universalupdater.bridge.JsonCodec
import io.universalupdater.bridge.NativeBridge
import io.universalupdater.config.GitHubProviderConfig
import io.universalupdater.config.TrustedKey
import io.universalupdater.config.UpdaterConfig
import io.universalupdater.model.DownloadStatus
import io.universalupdater.model.InstallOutcome
import io.universalupdater.model.ReleaseChannel
import io.universalupdater.model.UpdateState
import io.universalupdater.model.UpdaterErrorKind
import io.universalupdater.model.UpdaterEvent
import io.universalupdater.model.UpdaterException
import io.universalupdater.orchestration.AndroidUpdateAdapter
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class UpdaterSdkContractTest {

    @Test
    fun initEncodesConfigAndDestroysHandleOnClose() {
        val fake = FakeNativeBridge()
        val config = UpdaterConfig(
            appId = "com.example.app",
            installedVersion = "1.0.0",
            githubProvider = GitHubProviderConfig(owner = "example", repo = "app"),
            trustedKeys = listOf(TrustedKey(keyId = "k1", publicKeyHex = "00".repeat(32))),
        )
        val adapter = AndroidUpdateAdapter(
            bridge = fake,
            config = config,
            architecture = "arm64-v8a",
            downloadDir = "/tmp/downloads",
            readAntiReplayJson = { null },
            saveAntiReplayJson = {},
            readAvailableStorageBytes = { 1024L * 1024L * 512L },
            readIsOffline = { false },
            eventPollIntervalMs = 60_000L,
        )
        assertEquals(1, fake.createCalls)
        assertTrue(fake.lastInitConfigJson!!.contains("\"platform\":\"android\""))
        assertTrue(fake.lastInitConfigJson!!.contains("\"architecture\":\"arm64-v8a\""))

        adapter.close()
        adapter.close() // idempotent
        assertEquals(1, fake.destroyCalls)
    }

    @Test
    fun mapsAllErrorKindsAndRetryabilityFromRustEnvelope() {
        val kinds = listOf(
            "validation" to UpdaterErrorKind.VALIDATION,
            "security" to UpdaterErrorKind.SECURITY,
            "network" to UpdaterErrorKind.NETWORK,
            "timeout" to UpdaterErrorKind.TIMEOUT,
            "rate_limit" to UpdaterErrorKind.RATE_LIMIT,
            "server" to UpdaterErrorKind.SERVER,
            "client" to UpdaterErrorKind.CLIENT,
            "not_found" to UpdaterErrorKind.NOT_FOUND,
            "unexpected_content" to UpdaterErrorKind.UNEXPECTED_CONTENT,
            "integrity" to UpdaterErrorKind.INTEGRITY,
            "insufficient_storage" to UpdaterErrorKind.INSUFFICIENT_STORAGE,
            "storage" to UpdaterErrorKind.STORAGE,
            "persistence" to UpdaterErrorKind.PERSISTENCE,
            "recovery" to UpdaterErrorKind.RECOVERY,
            "concurrency" to UpdaterErrorKind.CONCURRENCY,
            "paused" to UpdaterErrorKind.PAUSED,
            "cancelled" to UpdaterErrorKind.CANCELLED,
            "state_transition" to UpdaterErrorKind.STATE_TRANSITION,
            "no_compatible_asset" to UpdaterErrorKind.NO_COMPATIBLE_ASSET,
        )
        for ((wire, expected) in kinds) {
            val raw = """{"ok":false,"data":null,"error":{"kind":"$wire","message":"boom","retryable":true}}"""
            val thrown = runCatching { JsonCodec.unwrap<Boolean>(raw) }.exceptionOrNull()
            assertTrue("expected UpdaterException for $wire", thrown is UpdaterException)
            val ue = thrown as UpdaterException
            assertEquals(expected, ue.kind)
            assertTrue(ue.retryable)
            assertEquals("boom", ue.message)
        }
    }

    @Test
    fun decodesAll15EventTypesAndCapsUnverifiedProgressBelow100() {
        val eventsJson = """
            {
              "ok": true,
              "error": null,
              "data": {
                "next_sequence": 16,
                "dropped_count": 0,
                "events": [
                  {"sequence":1,"session_id":"s1","timestamp":"2026-01-01T00:00:00Z","state":"checking","event":{"type":"update_check_started","provider_id":"github","channel":"stable"}},
                  {"sequence":2,"session_id":"s1","timestamp":"2026-01-01T00:00:01Z","state":"update_available","event":{"type":"update_check_completed","provider_id":"github","update_available":true,"from_cache":false}},
                  {"sequence":3,"session_id":"s1","timestamp":"2026-01-01T00:00:02Z","state":"update_available","event":{"type":"update_available","version":"2.0.0","channel":"stable","mandatory":true,"release_notes":"Fixes","manifest_verified":true}},
                  {"sequence":4,"session_id":"s1","timestamp":"2026-01-01T00:00:03Z","state":"up_to_date","event":{"type":"no_update_available","installed_version":"1.0.0","checked_version":"1.0.0","reason":"already_latest"}},
                  {"sequence":5,"session_id":"s1","timestamp":"2026-01-01T00:00:04Z","state":"update_available","event":{"type":"manifest_verified","version":"2.0.0","channel":"stable","manifest_sequence":7,"key_id":"k1","asset_filename":"app.apk","asset_size":1024}},
                  {"sequence":6,"session_id":"s1","timestamp":"2026-01-01T00:00:05Z","state":"downloading","event":{"type":"download_started","download_id":"d1","asset_filename":"app.apk","expected_size":1024,"resumed":false}},
                  {"sequence":7,"session_id":"s1","timestamp":"2026-01-01T00:00:06Z","state":"downloading","event":{"type":"download_progress","progress":{"download_id":"d1","bytes_downloaded":1024,"total_bytes":1024,"speed_bytes_per_sec":512,"eta_seconds":0,"status":"downloading","resumed":false,"attempt":1}}},
                  {"sequence":8,"session_id":"s1","timestamp":"2026-01-01T00:00:07Z","state":"download_paused","event":{"type":"download_paused","download_id":"d1","bytes_downloaded":512}},
                  {"sequence":9,"session_id":"s1","timestamp":"2026-01-01T00:00:08Z","state":"downloading","event":{"type":"download_resumed","download_id":"d1","resumed_from_bytes":512}},
                  {"sequence":10,"session_id":"s1","timestamp":"2026-01-01T00:00:09Z","state":"downloaded","event":{"type":"download_completed","download_id":"d1","size":1024,"resumed":true}},
                  {"sequence":11,"session_id":"s1","timestamp":"2026-01-01T00:00:10Z","state":"verifying","event":{"type":"verification_started","version":"2.0.0","asset_filename":"app.apk"}},
                  {"sequence":12,"session_id":"s1","timestamp":"2026-01-01T00:00:11Z","state":"verified","event":{"type":"verification_completed","version":"2.0.0","asset_filename":"app.apk","size":1024,"sha256":"abc"}},
                  {"sequence":13,"session_id":"s1","timestamp":"2026-01-01T00:00:12Z","state":"ready_for_installation","event":{"type":"update_ready","version":"2.0.0","channel":"stable","asset_filename":"app.apk","size":1024,"sha256":"abc","mandatory":true}},
                  {"sequence":14,"session_id":"s1","timestamp":"2026-01-01T00:00:13Z","state":"failed","event":{"type":"update_failed","kind":"network","message":"offline","retryable":true,"stage":"downloading"}},
                  {"sequence":15,"session_id":"s1","timestamp":"2026-01-01T00:00:14Z","state":"cancelled","event":{"type":"update_cancelled","stage":"downloading","reason":"user"}}
                ]
              }
            }
        """.trimIndent()

        val batch = JsonCodec.decodePolledEvents(eventsJson)
        assertEquals(16L, batch.nextSequence)
        assertEquals(15, batch.events.size)
        assertTrue(batch.events[0] is UpdaterEvent.UpdateCheckStarted)
        assertTrue(batch.events[1] is UpdaterEvent.UpdateCheckCompleted)
        assertTrue(batch.events[2] is UpdaterEvent.UpdateAvailable)
        assertTrue(batch.events[3] is UpdaterEvent.NoUpdateAvailable)
        assertTrue(batch.events[4] is UpdaterEvent.ManifestVerified)
        assertTrue(batch.events[5] is UpdaterEvent.DownloadStarted)
        val progress = (batch.events[6] as UpdaterEvent.DownloadProgressUpdated).progress
        assertEquals(DownloadStatus.DOWNLOADING, progress.status)
        assertNotNull(progress.percentage)
        assertTrue("unverified download must stay below 100%", progress.percentage!! < 100.0)
        assertTrue(batch.events[7] is UpdaterEvent.DownloadPaused)
        assertTrue(batch.events[8] is UpdaterEvent.DownloadResumed)
        assertTrue(batch.events[9] is UpdaterEvent.DownloadCompleted)
        assertTrue(batch.events[10] is UpdaterEvent.VerificationStarted)
        assertTrue(batch.events[11] is UpdaterEvent.VerificationCompleted)
        assertTrue(batch.events[12] is UpdaterEvent.UpdateReady)
        assertTrue(batch.events[13] is UpdaterEvent.UpdateFailed)
        assertTrue(batch.events[14] is UpdaterEvent.UpdateCancelled)
    }

    @Test
    fun checkDownloadPauseResumeRecoveryAndInstallFlowUpdatesStateAndPersistsAntiReplay() = runTest {
        val dispatcher = StandardTestDispatcher(testScheduler)
        val fake = FakeNativeBridge()
        var savedAntiReplay: String? = null
        val observedEvents = mutableListOf<UpdaterEvent>()

        val adapter = AndroidUpdateAdapter(
            bridge = fake,
            config = UpdaterConfig(appId = "com.example.app", installedVersion = "1.0.0"),
            architecture = "arm64-v8a",
            downloadDir = "/tmp/downloads",
            readAntiReplayJson = { """{"highest_manifest_sequence":1}""" },
            saveAntiReplayJson = { savedAntiReplay = it },
            readAvailableStorageBytes = { 10_000_000L },
            readIsOffline = { false },
            onEventCallback = { observedEvents.add(it) },
            ioDispatcher = dispatcher,
            eventPollIntervalMs = 60_000L,
        )

        val check = adapter.checkForUpdates()
        assertTrue(check.updateAvailable)
        assertEquals(UpdateState.UPDATE_AVAILABLE, adapter.state.value)
        assertNotNull(savedAntiReplay)
        assertEquals(10_000_000L, fake.lastStorageBytes)

        val artifact = adapter.startDownload()
        assertEquals("2.0.0", artifact.version)
        assertEquals(UpdateState.READY_FOR_INSTALLATION, adapter.state.value)

        adapter.pauseDownload()
        assertEquals(UpdateState.DOWNLOAD_PAUSED, adapter.state.value)

        val resumed = adapter.resumeDownload()
        assertEquals("2.0.0", resumed.version)
        assertEquals(UpdateState.READY_FOR_INSTALLATION, adapter.state.value)

        adapter.setChannel(ReleaseChannel.PRERELEASE)
        assertEquals("prerelease", fake.lastChannel)

        val recovered = adapter.recoverSessions()
        assertEquals(1, recovered.size)
        assertEquals(UpdateState.READY_FOR_INSTALLATION, recovered[0].restoredState)

        adapter.reportInstallOutcomeAsync(InstallOutcome.Success(artifact.sessionId))
        advanceUntilIdle()
        assertEquals(UpdateState.COMPLETED, adapter.state.value)

        assertFalse(adapter.cancelUpdate("test"))
        assertNull(adapter.lastError.value)
        assertTrue(observedEvents.isNotEmpty())
        adapter.close()
    }

    @Test
    fun storageFailurePropagatesAsInsufficientStorageError() = runTest {
        val dispatcher = StandardTestDispatcher(testScheduler)
        val fake = FakeNativeBridge().apply {
            startUpdateResponse =
                """{"ok":false,"data":null,"error":{"kind":"insufficient_storage","message":"need 50MB free","retryable":false}}"""
        }
        val adapter = AndroidUpdateAdapter(
            bridge = fake,
            config = UpdaterConfig(appId = "com.example.app", installedVersion = "1.0.0"),
            architecture = "arm64-v8a",
            downloadDir = "/tmp/downloads",
            readAntiReplayJson = { null },
            saveAntiReplayJson = {},
            readAvailableStorageBytes = { 1024L },
            readIsOffline = { false },
            ioDispatcher = dispatcher,
            eventPollIntervalMs = 60_000L,
        )

        val err = runCatching { adapter.startDownload() }.exceptionOrNull() as? UpdaterException
        assertNotNull(err)
        assertEquals(UpdaterErrorKind.INSUFFICIENT_STORAGE, err!!.kind)
        assertFalse(err.retryable)
        assertEquals(UpdaterErrorKind.INSUFFICIENT_STORAGE, adapter.lastError.value?.kind)
        adapter.close()
    }

    @Test
    fun coroutineCancellationSignalsNativeCancel() = runTest {
        val dispatcher = StandardTestDispatcher(testScheduler)
        val started = CompletableDeferred<Unit>()
        val fake = FakeNativeBridge().apply {
            onStartUpdate = {
                started.complete(Unit)
                throw CancellationException("job cancelled")
            }
        }
        val adapter = AndroidUpdateAdapter(
            bridge = fake,
            config = UpdaterConfig(appId = "com.example.app", installedVersion = "1.0.0"),
            architecture = "arm64-v8a",
            downloadDir = "/tmp/downloads",
            readAntiReplayJson = { null },
            saveAntiReplayJson = {},
            readAvailableStorageBytes = { 10_000_000L },
            readIsOffline = { false },
            ioDispatcher = dispatcher,
            eventPollIntervalMs = 60_000L,
        )

        val job = launch { adapter.startDownload() }
        advanceUntilIdle()
        assertTrue(job.isCancelled)
        assertEquals(1, fake.cancelCalls)
        adapter.close()
    }

    private class FakeNativeBridge : NativeBridge {
        var createCalls = 0
        var destroyCalls = 0
        var cancelCalls = 0
        var lastInitConfigJson: String? = null
        var lastStorageBytes: Long? = null
        var lastChannel: String? = null
        var onStartUpdate: (() -> String)? = null
        private var currentState = "idle"
        private var emittedEvent = false

        var startUpdateResponse: String = """
            {"ok":true,"error":null,"data":{
              "session_id":"s1","app_id":"com.example.app","version":"2.0.0",
              "channel":"stable","filename":"app-2.0.0.apk","path":"/tmp/downloads/app-2.0.0.apk",
              "size":1024,"sha256":"${"a".repeat(64)}","manifest_sequence":2,
              "mandatory":false,"release_notes":"Bug fixes","verified_at":"2026-01-01T00:00:00Z"
            }}
        """.trimIndent()

        override fun create(configJson: String): String {
            createCalls++
            lastInitConfigJson = configJson
            return """{"ok":true,"data":1,"error":null}"""
        }

        override fun destroy(handle: Long): String {
            destroyCalls++
            return """{"ok":true,"data":true,"error":null}"""
        }

        override fun updateAvailableStorage(handle: Long, availableBytes: Long): String {
            lastStorageBytes = availableBytes
            return """{"ok":true,"data":true,"error":null}"""
        }

        override fun setOffline(handle: Long, offline: Boolean): String =
            """{"ok":true,"data":true,"error":null}"""

        override fun setChannel(handle: Long, channel: String): String {
            lastChannel = channel
            return """{"ok":true,"data":true,"error":null}"""
        }

        override fun checkForUpdates(handle: Long): String {
            currentState = "update_available"
            return """
                {"ok":true,"error":null,"data":{
                  "session_id":"s1","state":"update_available","update_available":true,"from_cache":false,
                  "available_update":{
                    "session_id":"s1","version":"2.0.0","channel":"stable","mandatory":false,
                    "manifest_verified":true,"release_notes":"Bug fixes","asset_filename":"app-2.0.0.apk",
                    "asset_size":1024,"from_cache":false,"state":"update_available"
                  }
                }}
            """.trimIndent()
        }

        override fun checkWithManifest(handle: Long, manifestJson: String): String =
            checkForUpdates(handle)

        override fun startUpdate(handle: Long): String {
            onStartUpdate?.let { return it() }
            currentState = "ready_for_installation"
            return startUpdateResponse
        }

        override fun pauseDownload(handle: Long): String {
            currentState = "download_paused"
            return """{"ok":true,"data":true,"error":null}"""
        }

        override fun resumeDownload(handle: Long): String {
            currentState = "ready_for_installation"
            return startUpdateResponse
        }

        override fun cancelSession(handle: Long, reason: String): String {
            cancelCalls++
            return """{"ok":true,"data":false,"error":null}"""
        }

        override fun markInstallationPending(handle: Long, sessionId: String): String {
            currentState = "installation_pending"
            return """{"ok":true,"data":true,"error":null}"""
        }

        override fun markInstallationCompleted(handle: Long, sessionId: String): String {
            currentState = "completed"
            return """{"ok":true,"data":true,"error":null}"""
        }

        override fun markInstallationFailed(handle: Long, sessionId: String, reason: String): String {
            currentState = "failed"
            return """{"ok":true,"data":true,"error":null}"""
        }

        override fun recoverSessions(handle: Long): String = """
            {"ok":true,"error":null,"data":[{
              "session_id":"s1","restored_state":"ready_for_installation","discarded":false,
              "reason":"verified artifact intact","verified_artifact":null
            }]}
        """.trimIndent()

        override fun cleanupExpiredSessions(handle: Long): String =
            """{"ok":true,"error":null,"data":{"expired_removed":0,"corrupt_removed":0}}"""

        override fun getState(handle: Long): String =
            """{"ok":true,"data":"$currentState","error":null}"""

        override fun getAvailableUpdate(handle: Long): String =
            """{"ok":true,"data":null,"error":null}"""

        override fun getVerifiedArtifact(handle: Long): String =
            """{"ok":true,"data":null,"error":null}"""

        override fun exportAntiReplayState(handle: Long): String =
            """{"ok":true,"data":{"highest_manifest_sequence":2},"error":null}"""

        override fun pollEvents(handle: Long, afterSequence: Long, maxEvents: Int): String {
            if (emittedEvent) {
                return """{"ok":true,"error":null,"data":{"next_sequence":2,"dropped_count":0,"events":[]}}"""
            }
            emittedEvent = true
            return """
                {"ok":true,"error":null,"data":{"next_sequence":2,"dropped_count":0,"events":[
                  {"sequence":1,"session_id":"s1","timestamp":"2026-01-01T00:00:00Z","state":"update_available",
                   "event":{"type":"update_available","version":"2.0.0","channel":"stable","mandatory":false,"release_notes":"Bug fixes","manifest_verified":true}}
                ]}}
            """.trimIndent()
        }
    }
}
