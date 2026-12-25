package io.universalupdater.bridge

import io.universalupdater.config.UpdaterConfig
import io.universalupdater.model.AvailableUpdate
import io.universalupdater.model.CheckResult
import io.universalupdater.model.CleanupReport
import io.universalupdater.model.DownloadProgress
import io.universalupdater.model.DownloadStatus
import io.universalupdater.model.RecoveryOutcome
import io.universalupdater.model.ReleaseChannel
import io.universalupdater.model.UpdateState
import io.universalupdater.model.UpdaterErrorKind
import io.universalupdater.model.UpdaterEvent
import io.universalupdater.model.UpdaterException
import io.universalupdater.model.VerifiedArtifact
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull

internal object JsonCodec {
    val json: Json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
    }

    fun encodeInitConfig(
        config: UpdaterConfig,
        architecture: String,
        downloadDir: String,
        antiReplayJson: String?,
        availableStorageBytes: Long?,
        isOffline: Boolean,
    ): String {
        val dto = InitConfigDto(
            appId = config.appId,
            installedVersion = config.installedVersion,
            architecture = architecture,
            platform = "android",
            downloadDir = downloadDir,
            channel = config.channel.wireName,
            minSupportedVersion = config.minSupportedVersion,
            allowDowngrade = config.allowDowngrade,
            requireSignedManifest = config.requireSignedManifest,
            trustedKeys = config.trustedKeys.map { TrustedKeyDto(it.keyId, it.publicKeyHex) },
            githubProvider = config.githubProvider?.let {
                GitHubProviderDto(
                    id = it.id,
                    owner = it.owner,
                    repo = it.repo,
                    apiBaseUrl = it.apiBaseUrl,
                    accessToken = it.accessToken,
                )
            },
            antiReplay = antiReplayJson?.let { runCatching { json.parseToJsonElement(it) }.getOrNull() },
            maxConcurrentDownloads = config.maxConcurrentDownloads,
            maxAssetSize = config.maxAssetSizeBytes,
            sessionTtlSeconds = config.sessionTtlSeconds,
            eventQueueCapacity = config.eventQueueCapacity,
            availableStorageBytes = availableStorageBytes,
            isOffline = isOffline,
        )
        return json.encodeToString(InitConfigDto.serializer(), dto)
    }

    inline fun <reified T> unwrap(rawJson: String): T {
        val envelope = json.decodeFromString(EnvelopeDto.serializer(), rawJson)
        if (!envelope.ok) {
            val err = envelope.error
                ?: ErrorDto(kind = "validation", message = "unknown native error", retryable = false)
            throw UpdaterException(
                kind = UpdaterErrorKind.fromWire(err.kind),
                message = err.message,
                retryable = err.retryable,
            )
        }
        val data = envelope.data
            ?: throw UpdaterException(
                kind = UpdaterErrorKind.VALIDATION,
                message = "native response omitted expected data payload",
            )
        return json.decodeFromJsonElement<T>(data)
    }

    fun unwrapNullableAvailable(rawJson: String): AvailableUpdate? {
        val envelope = json.decodeFromString(EnvelopeDto.serializer(), rawJson)
        if (!envelope.ok) throw toException(envelope.error)
        val data = envelope.data ?: return null
        if (data.toString() == "null") return null
        return json.decodeFromJsonElement(AvailableUpdateDto.serializer(), data).toModel()
    }

    fun unwrapNullableArtifact(rawJson: String): VerifiedArtifact? {
        val envelope = json.decodeFromString(EnvelopeDto.serializer(), rawJson)
        if (!envelope.ok) throw toException(envelope.error)
        val data = envelope.data ?: return null
        if (data.toString() == "null") return null
        return json.decodeFromJsonElement(VerifiedArtifactDto.serializer(), data).toModel()
    }

    fun decodeCheckResult(rawJson: String): CheckResult =
        unwrap<CheckResultDto>(rawJson).toModel()

    fun decodeArtifact(rawJson: String): VerifiedArtifact =
        unwrap<VerifiedArtifactDto>(rawJson).toModel()

    fun decodeRecoveryOutcomes(rawJson: String): List<RecoveryOutcome> =
        unwrap<List<RecoveryOutcomeDto>>(rawJson).map { it.toModel() }

    fun decodeCleanupReport(rawJson: String): CleanupReport =
        unwrap<CleanupReportDto>(rawJson).toModel()

    fun decodePolledEvents(rawJson: String): PolledEventsBatch {
        val dto = unwrap<PolledEventsDto>(rawJson)
        val mapped = dto.events.mapNotNull(::mapEnvelope)
        return PolledEventsBatch(
            nextSequence = dto.nextSequence,
            droppedCount = dto.droppedCount,
            events = mapped,
        )
    }

    private fun toException(err: ErrorDto?): UpdaterException =
        UpdaterException(
            kind = UpdaterErrorKind.fromWire(err?.kind ?: "validation"),
            message = err?.message ?: "unknown native error",
            retryable = err?.retryable ?: false,
        )

    private fun mapEnvelope(dto: EventEnvelopeDto): UpdaterEvent? {
        val obj = dto.event as? JsonObject ?: return null
        val type = obj["type"]?.jsonPrimitive?.content ?: return null
        val state = UpdateState.fromWire(dto.state)
        return when (type) {
            "update_check_started" -> UpdaterEvent.UpdateCheckStarted(
                sequence = dto.sequence,
                sessionId = dto.sessionId,
                timestampIso = dto.timestamp,
                state = state,
                providerId = obj.str("provider_id") ?: "unknown",
                channel = parseChannel(obj.str("channel")),
            )

            "update_check_completed" -> UpdaterEvent.UpdateCheckCompleted(
                sequence = dto.sequence,
                sessionId = dto.sessionId,
                timestampIso = dto.timestamp,
                state = state,
                providerId = obj.str("provider_id") ?: "unknown",
                updateAvailable = obj.bool("update_available") ?: false,
                fromCache = obj.bool("from_cache") ?: false,
            )

            "update_available" -> UpdaterEvent.UpdateAvailable(
                sequence = dto.sequence,
                sessionId = dto.sessionId,
                timestampIso = dto.timestamp,
                state = state,
                version = obj.str("version") ?: "",
                channel = parseChannel(obj.str("channel")),
                mandatory = obj.bool("mandatory") ?: false,
                releaseNotes = obj.str("release_notes"),
                manifestVerified = obj.bool("manifest_verified") ?: false,
            )

            "no_update_available" -> UpdaterEvent.NoUpdateAvailable(
                sequence = dto.sequence,
                sessionId = dto.sessionId,
                timestampIso = dto.timestamp,
                state = state,
                installedVersion = obj.str("installed_version") ?: "",
                checkedVersion = obj.str("checked_version"),
                reason = obj.str("reason") ?: "up_to_date",
            )

            "manifest_verified" -> UpdaterEvent.ManifestVerified(
                sequence = dto.sequence,
                sessionId = dto.sessionId,
                timestampIso = dto.timestamp,
                state = state,
                version = obj.str("version") ?: "",
                channel = parseChannel(obj.str("channel")),
                manifestSequence = obj.long("manifest_sequence") ?: 0L,
                keyId = obj.str("key_id") ?: "",
                assetFilename = obj.str("asset_filename") ?: "",
                assetSize = obj.long("asset_size") ?: 0L,
            )

            "download_started" -> UpdaterEvent.DownloadStarted(
                sequence = dto.sequence,
                sessionId = dto.sessionId,
                timestampIso = dto.timestamp,
                state = state,
                downloadId = obj.str("download_id") ?: "",
                assetFilename = obj.str("asset_filename") ?: "",
                expectedSize = obj.long("expected_size"),
                resumed = obj.bool("resumed") ?: false,
            )

            "download_progress" -> {
                val p = obj["progress"] as? JsonObject ?: return null
                val total = p.long("total_bytes")
                val downloaded = p.long("bytes_downloaded") ?: 0L
                val status = DownloadStatus.fromWire(p.str("status") ?: "downloading")
                val pct = when {
                    total == null || total <= 0L -> null
                    status == DownloadStatus.VERIFIED -> 100.0
                    else -> ((downloaded.toDouble() / total.toDouble()) * 100.0).coerceIn(0.0, 99.9)
                }
                UpdaterEvent.DownloadProgressUpdated(
                    sequence = dto.sequence,
                    sessionId = dto.sessionId,
                    timestampIso = dto.timestamp,
                    state = state,
                    progress = DownloadProgress(
                        downloadId = p.str("download_id") ?: "",
                        bytesDownloaded = downloaded,
                        totalBytes = total,
                        percentage = p.double("percentage") ?: pct,
                        speedBytesPerSec = p.long("speed_bytes_per_sec"),
                        etaSeconds = p.long("eta_seconds"),
                        status = status,
                        resumed = p.bool("resumed") ?: false,
                        attempt = p.int("attempt") ?: 1,
                    ),
                )
            }

            "download_paused" -> UpdaterEvent.DownloadPaused(
                sequence = dto.sequence,
                sessionId = dto.sessionId,
                timestampIso = dto.timestamp,
                state = state,
                downloadId = obj.str("download_id"),
                bytesDownloaded = obj.long("bytes_downloaded"),
            )

            "download_resumed" -> UpdaterEvent.DownloadResumed(
                sequence = dto.sequence,
                sessionId = dto.sessionId,
                timestampIso = dto.timestamp,
                state = state,
                downloadId = obj.str("download_id") ?: "",
                resumedFromBytes = obj.long("resumed_from_bytes") ?: 0L,
            )

            "download_completed" -> UpdaterEvent.DownloadCompleted(
                sequence = dto.sequence,
                sessionId = dto.sessionId,
                timestampIso = dto.timestamp,
                state = state,
                downloadId = obj.str("download_id") ?: "",
                size = obj.long("size") ?: 0L,
                resumed = obj.bool("resumed") ?: false,
            )

            "verification_started" -> UpdaterEvent.VerificationStarted(
                sequence = dto.sequence,
                sessionId = dto.sessionId,
                timestampIso = dto.timestamp,
                state = state,
                version = obj.str("version") ?: "",
                assetFilename = obj.str("asset_filename") ?: "",
            )

            "verification_completed" -> UpdaterEvent.VerificationCompleted(
                sequence = dto.sequence,
                sessionId = dto.sessionId,
                timestampIso = dto.timestamp,
                state = state,
                version = obj.str("version") ?: "",
                assetFilename = obj.str("asset_filename") ?: "",
                size = obj.long("size") ?: 0L,
                sha256 = obj.str("sha256") ?: "",
            )

            "update_ready" -> UpdaterEvent.UpdateReady(
                sequence = dto.sequence,
                sessionId = dto.sessionId,
                timestampIso = dto.timestamp,
                state = state,
                version = obj.str("version") ?: "",
                channel = parseChannel(obj.str("channel")),
                assetFilename = obj.str("asset_filename") ?: "",
                size = obj.long("size") ?: 0L,
                sha256 = obj.str("sha256") ?: "",
                mandatory = obj.bool("mandatory") ?: false,
            )

            "update_failed" -> UpdaterEvent.UpdateFailed(
                sequence = dto.sequence,
                sessionId = dto.sessionId,
                timestampIso = dto.timestamp,
                state = state,
                kind = UpdaterErrorKind.fromWire(obj.str("kind") ?: "unknown"),
                message = obj.str("message") ?: "update failed",
                retryable = obj.bool("retryable") ?: false,
                stage = UpdateState.fromWire(obj.str("stage") ?: "failed"),
            )

            "update_cancelled" -> UpdaterEvent.UpdateCancelled(
                sequence = dto.sequence,
                sessionId = dto.sessionId,
                timestampIso = dto.timestamp,
                state = state,
                stage = UpdateState.fromWire(obj.str("stage") ?: "cancelled"),
                reason = obj.str("reason"),
            )

            else -> null
        }
    }

    private fun parseChannel(raw: String?): ReleaseChannel =
        if (raw.equals("prerelease", ignoreCase = true)) {
            ReleaseChannel.PRERELEASE
        } else {
            ReleaseChannel.STABLE
        }

    private fun JsonObject.str(key: String): String? =
        get(key)?.jsonPrimitive?.takeUnless { it.isString && it.content.isEmpty() && key == "checked_version" }
            ?.let { prim ->
                val raw = prim.content
                if (raw == "null") null else raw
            }

    private fun JsonObject.long(key: String): Long? = get(key)?.jsonPrimitive?.longOrNull
    private fun JsonObject.int(key: String): Int? = get(key)?.jsonPrimitive?.intOrNull
    private fun JsonObject.double(key: String): Double? = get(key)?.jsonPrimitive?.doubleOrNull
    private fun JsonObject.bool(key: String): Boolean? = get(key)?.jsonPrimitive?.booleanOrNull
}

internal data class PolledEventsBatch(
    val nextSequence: Long,
    val droppedCount: Long,
    val events: List<UpdaterEvent>,
)

@Serializable
internal data class EnvelopeDto(
    val ok: Boolean,
    val data: JsonElement? = null,
    val error: ErrorDto? = null,
)

@Serializable
internal data class ErrorDto(
    val kind: String,
    val message: String,
    val retryable: Boolean = false,
)

@Serializable
internal data class TrustedKeyDto(
    @SerialName("key_id") val keyId: String,
    @SerialName("public_key_hex") val publicKeyHex: String,
)

@Serializable
internal data class GitHubProviderDto(
    val id: String,
    val owner: String,
    val repo: String,
    @SerialName("api_base_url") val apiBaseUrl: String? = null,
    @SerialName("access_token") val accessToken: String? = null,
)

@Serializable
internal data class InitConfigDto(
    @SerialName("app_id") val appId: String,
    @SerialName("installed_version") val installedVersion: String,
    val architecture: String,
    val platform: String,
    @SerialName("download_dir") val downloadDir: String,
    val channel: String,
    @SerialName("min_supported_version") val minSupportedVersion: String? = null,
    @SerialName("allow_downgrade") val allowDowngrade: Boolean,
    @SerialName("require_signed_manifest") val requireSignedManifest: Boolean,
    @SerialName("trusted_keys") val trustedKeys: List<TrustedKeyDto>,
    @SerialName("github_provider") val githubProvider: GitHubProviderDto? = null,
    @SerialName("anti_replay") val antiReplay: JsonElement? = null,
    @SerialName("max_concurrent_downloads") val maxConcurrentDownloads: Int,
    @SerialName("max_asset_size") val maxAssetSize: Long? = null,
    @SerialName("session_ttl_seconds") val sessionTtlSeconds: Long,
    @SerialName("event_queue_capacity") val eventQueueCapacity: Int,
    @SerialName("available_storage_bytes") val availableStorageBytes: Long? = null,
    @SerialName("is_offline") val isOffline: Boolean,
)

@Serializable
internal data class AvailableUpdateDto(
    @SerialName("session_id") val sessionId: String,
    val version: String,
    val channel: String,
    val mandatory: Boolean,
    @SerialName("manifest_verified") val manifestVerified: Boolean,
    @SerialName("release_notes") val releaseNotes: String? = null,
    @SerialName("asset_filename") val assetFilename: String? = null,
    @SerialName("asset_size") val assetSize: Long? = null,
    @SerialName("from_cache") val fromCache: Boolean,
    val state: String,
) {
    fun toModel(): AvailableUpdate = AvailableUpdate(
        sessionId = sessionId,
        version = version,
        channel = if (channel == "prerelease") ReleaseChannel.PRERELEASE else ReleaseChannel.STABLE,
        mandatory = mandatory,
        manifestVerified = manifestVerified,
        releaseNotes = releaseNotes,
        assetFilename = assetFilename,
        assetSize = assetSize,
        fromCache = fromCache,
        state = UpdateState.fromWire(state),
    )
}

@Serializable
internal data class CheckResultDto(
    @SerialName("session_id") val sessionId: String,
    val state: String,
    @SerialName("update_available") val updateAvailable: Boolean,
    @SerialName("from_cache") val fromCache: Boolean,
    @SerialName("available_update") val availableUpdate: AvailableUpdateDto? = null,
) {
    fun toModel(): CheckResult = CheckResult(
        sessionId = sessionId,
        state = UpdateState.fromWire(state),
        updateAvailable = updateAvailable,
        fromCache = fromCache,
        availableUpdate = availableUpdate?.toModel(),
    )
}

@Serializable
internal data class VerifiedArtifactDto(
    @SerialName("session_id") val sessionId: String,
    @SerialName("app_id") val appId: String,
    val version: String,
    val channel: String,
    val filename: String,
    val path: String,
    val size: Long,
    val sha256: String,
    @SerialName("manifest_sequence") val manifestSequence: Long,
    val mandatory: Boolean,
    @SerialName("release_notes") val releaseNotes: String? = null,
    @SerialName("verified_at") val verifiedAt: String,
) {
    fun toModel(): VerifiedArtifact = VerifiedArtifact(
        sessionId = sessionId,
        appId = appId,
        version = version,
        channel = if (channel == "prerelease") ReleaseChannel.PRERELEASE else ReleaseChannel.STABLE,
        filename = filename,
        path = path,
        size = size,
        sha256 = sha256,
        manifestSequence = manifestSequence,
        mandatory = mandatory,
        releaseNotes = releaseNotes,
        verifiedAtIso = verifiedAt,
    )
}

@Serializable
internal data class RecoveryOutcomeDto(
    @SerialName("session_id") val sessionId: String,
    @SerialName("restored_state") val restoredState: String,
    @SerialName("verified_artifact") val verifiedArtifact: VerifiedArtifactDto? = null,
    val discarded: Boolean,
    val reason: String,
) {
    fun toModel(): RecoveryOutcome = RecoveryOutcome(
        sessionId = sessionId,
        restoredState = UpdateState.fromWire(restoredState),
        verifiedArtifact = verifiedArtifact?.toModel(),
        discarded = discarded,
        reason = reason,
    )
}

@Serializable
internal data class CleanupReportDto(
    @SerialName("expired_removed") val expiredRemoved: Int,
    @SerialName("corrupt_removed") val corruptRemoved: Int,
) {
    fun toModel(): CleanupReport = CleanupReport(expiredRemoved, corruptRemoved)
}

@Serializable
internal data class EventEnvelopeDto(
    val sequence: Long,
    @SerialName("session_id") val sessionId: String? = null,
    val timestamp: String,
    val state: String,
    val event: JsonElement,
)

@Serializable
internal data class PolledEventsDto(
    @SerialName("next_sequence") val nextSequence: Long,
    @SerialName("dropped_count") val droppedCount: Long,
    val events: List<EventEnvelopeDto>,
)
