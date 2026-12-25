package io.universalupdater.compose

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import io.universalupdater.model.AvailableUpdate
import io.universalupdater.model.DownloadProgress
import io.universalupdater.model.DownloadStatus
import io.universalupdater.model.UpdateState
import io.universalupdater.model.UpdaterException
import java.util.Locale

/**
 * Displays an available update card using the host app's [MaterialTheme].
 * Supports light and dark themes automatically with no hardcoded branding.
 */
@Composable
fun UpdateAvailableCard(
    update: AvailableUpdate,
    onDownloadClick: () -> Unit,
    modifier: Modifier = Modifier,
    onDismissClick: (() -> Unit)? = null,
    downloadEnabled: Boolean = true,
) {
    val assetSize = update.assetSize
    val releaseNotes = update.releaseNotes

    Card(
        modifier = modifier
            .fillMaxWidth()
            .semantics {
                contentDescription = if (update.mandatory) {
                    "Required update ${update.version} available"
                } else {
                    "Update ${update.version} available"
                }
            },
        colors = CardDefaults.cardColors(
            containerColor = MaterialTheme.colorScheme.surfaceContainerLow,
            contentColor = MaterialTheme.colorScheme.onSurface,
        ),
    ) {
        Column(modifier = Modifier.padding(16.dp)) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = "Version ${update.version}",
                    style = MaterialTheme.typography.titleMedium,
                    modifier = Modifier.semantics { heading() },
                )
                if (update.mandatory) {
                    Text(
                        text = "Required",
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
            }

            if (assetSize != null && assetSize > 0L) {
                Spacer(modifier = Modifier.height(4.dp))
                Text(
                    text = formatBytes(assetSize),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            if (!releaseNotes.isNullOrBlank()) {
                Spacer(modifier = Modifier.height(8.dp))
                Text(
                    text = releaseNotes,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            Spacer(modifier = Modifier.height(16.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.End,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (!update.mandatory && onDismissClick != null) {
                    TextButton(onClick = onDismissClick) {
                        Text(text = "Later")
                    }
                    Spacer(modifier = Modifier.width(8.dp))
                }
                Button(
                    onClick = onDownloadClick,
                    enabled = downloadEnabled,
                ) {
                    Text(text = "Download update")
                }
            }
        }
    }
}

/**
 * Displays live download progress reported by the Rust download engine.
 *
 * Determinate progress stays strictly below 100% until [DownloadProgress.status]
 * reaches [DownloadStatus.VERIFIED]. Renders an indeterminate bar when total size is unknown.
 */
@Composable
fun DownloadProgressIndicator(
    progress: DownloadProgress,
    modifier: Modifier = Modifier,
    onPauseClick: (() -> Unit)? = null,
    onResumeClick: (() -> Unit)? = null,
    onCancelClick: (() -> Unit)? = null,
) {
    val rawPercentage = progress.percentage
    val totalBytes = progress.totalBytes
    val speedBytesPerSec = progress.speedBytesPerSec
    val etaSeconds = progress.etaSeconds

    val displayPct: Float? = when {
        progress.status == DownloadStatus.VERIFIED -> 100f
        rawPercentage != null -> rawPercentage.toFloat().coerceIn(0f, 99.9f)
        else -> null
    }
    val statusLabel = downloadStatusLabel(progress.status)

    Surface(
        modifier = modifier
            .fillMaxWidth()
            .semantics {
                liveRegion = LiveRegionMode.Polite
                contentDescription = if (displayPct != null) {
                    "$statusLabel, ${displayPct.toInt()} percent"
                } else {
                    statusLabel
                }
            },
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        shape = MaterialTheme.shapes.medium,
    ) {
        Column(modifier = Modifier.padding(16.dp)) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = statusLabel,
                    style = MaterialTheme.typography.titleSmall,
                )
                Text(
                    text = if (displayPct != null) {
                        "${displayPct.toInt()}%"
                    } else {
                        formatBytes(progress.bytesDownloaded)
                    },
                    style = MaterialTheme.typography.labelLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            Spacer(modifier = Modifier.height(8.dp))
            if (displayPct != null) {
                LinearProgressIndicator(
                    progress = { (displayPct / 100f).coerceIn(0f, 1f) },
                    modifier = Modifier.fillMaxWidth(),
                )
            } else {
                LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
            }

            val metaParts = buildList {
                if (totalBytes != null && totalBytes > 0L) {
                    add("${formatBytes(progress.bytesDownloaded)} / ${formatBytes(totalBytes)}")
                }
                if (speedBytesPerSec != null && speedBytesPerSec > 0L) {
                    add("${formatBytes(speedBytesPerSec)}/s")
                }
                if (etaSeconds != null && etaSeconds >= 0L) {
                    add(formatEta(etaSeconds))
                }
            }
            if (metaParts.isNotEmpty()) {
                Spacer(modifier = Modifier.height(6.dp))
                Text(
                    text = metaParts.joinToString(" · "),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            val showPause = progress.status == DownloadStatus.DOWNLOADING && onPauseClick != null
            val showResume = progress.status == DownloadStatus.PAUSED && onResumeClick != null
            val showCancel = (
                progress.status == DownloadStatus.QUEUED ||
                    progress.status == DownloadStatus.DOWNLOADING ||
                    progress.status == DownloadStatus.PAUSED ||
                    progress.status == DownloadStatus.RETRYING
                ) && onCancelClick != null

            if (showPause || showResume || showCancel) {
                Spacer(modifier = Modifier.height(12.dp))
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.End,
                ) {
                    if (showPause && onPauseClick != null) {
                        OutlinedButton(onClick = onPauseClick) {
                            Text(text = "Pause")
                        }
                    }
                    if (showResume && onResumeClick != null) {
                        Button(onClick = onResumeClick) {
                            Text(text = "Resume")
                        }
                    }
                    if (showCancel && onCancelClick != null) {
                        if (showPause || showResume) {
                            Spacer(modifier = Modifier.width(8.dp))
                        }
                        TextButton(onClick = onCancelClick) {
                            Text(text = "Cancel")
                        }
                    }
                }
            }
        }
    }
}

/**
 * Compact semantic indicator reflecting the active [UpdateState].
 */
@Composable
fun UpdateStatusIndicator(
    state: UpdateState,
    modifier: Modifier = Modifier,
) {
    val label = updateStateLabel(state)
    val contentColor = when (state) {
        UpdateState.FAILED -> MaterialTheme.colorScheme.error
        UpdateState.VERIFIED,
        UpdateState.READY_FOR_INSTALLATION,
        UpdateState.COMPLETED,
        -> MaterialTheme.colorScheme.primary

        else -> MaterialTheme.colorScheme.onSurfaceVariant
    }

    Row(
        modifier = modifier.semantics {
            liveRegion = LiveRegionMode.Polite
            contentDescription = "Update status: $label"
        },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (state.isBusy) {
            CircularProgressIndicator(
                modifier = Modifier.size(16.dp),
                strokeWidth = 2.dp,
                color = contentColor,
            )
        }
        Text(
            text = label,
            style = MaterialTheme.typography.bodyMedium,
            color = contentColor,
        )
    }
}

/**
 * Displays a classified [UpdaterException] with an optional retry action
 * rendered only when [UpdaterException.retryable] is `true`.
 */
@Composable
fun UpdateErrorView(
    error: UpdaterException,
    modifier: Modifier = Modifier,
    onRetryClick: (() -> Unit)? = null,
    onDismissClick: (() -> Unit)? = null,
) {
    Card(
        modifier = modifier
            .fillMaxWidth()
            .semantics {
                liveRegion = LiveRegionMode.Assertive
                contentDescription = "Update error: ${error.message}"
            },
        colors = CardDefaults.cardColors(
            containerColor = MaterialTheme.colorScheme.errorContainer,
            contentColor = MaterialTheme.colorScheme.onErrorContainer,
        ),
    ) {
        Column(modifier = Modifier.padding(16.dp)) {
            Text(
                text = "Update unsuccessful",
                style = MaterialTheme.typography.titleSmall,
                modifier = Modifier.semantics { heading() },
            )
            Spacer(modifier = Modifier.height(4.dp))
            Text(
                text = error.message,
                style = MaterialTheme.typography.bodyMedium,
            )

            val showRetry = error.retryable && onRetryClick != null
            val showDismiss = onDismissClick != null
            if (showRetry || showDismiss) {
                Spacer(modifier = Modifier.height(12.dp))
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.End,
                ) {
                    if (showDismiss && onDismissClick != null) {
                        TextButton(onClick = onDismissClick) {
                            Text(text = "Dismiss")
                        }
                    }
                    if (showRetry && onRetryClick != null) {
                        if (showDismiss) {
                            Spacer(modifier = Modifier.width(8.dp))
                        }
                        Button(onClick = onRetryClick) {
                            Text(text = "Retry")
                        }
                    }
                }
            }
        }
    }
}

private fun updateStateLabel(state: UpdateState): String = when (state) {
    UpdateState.IDLE -> "Idle"
    UpdateState.CHECKING -> "Checking for updates"
    UpdateState.UPDATE_AVAILABLE -> "Update available"
    UpdateState.UP_TO_DATE -> "Up to date"
    UpdateState.DOWNLOADING -> "Downloading update"
    UpdateState.DOWNLOAD_PAUSED -> "Download paused"
    UpdateState.DOWNLOADED -> "Download complete"
    UpdateState.VERIFYING -> "Verifying update"
    UpdateState.VERIFIED -> "Update verified"
    UpdateState.READY_FOR_INSTALLATION -> "Ready to install"
    UpdateState.INSTALLATION_PENDING -> "Waiting for installation confirmation"
    UpdateState.COMPLETED -> "Update installed"
    UpdateState.FAILED -> "Update failed"
    UpdateState.CANCELLED -> "Update cancelled"
}

private fun downloadStatusLabel(status: DownloadStatus): String = when (status) {
    DownloadStatus.QUEUED -> "Preparing download"
    DownloadStatus.DOWNLOADING -> "Downloading"
    DownloadStatus.PAUSED -> "Paused"
    DownloadStatus.RETRYING -> "Retrying download"
    DownloadStatus.VERIFYING -> "Verifying integrity"
    DownloadStatus.VERIFIED -> "Verified"
    DownloadStatus.FAILED -> "Download failed"
    DownloadStatus.CANCELLED -> "Download cancelled"
}

private fun formatBytes(bytes: Long): String {
    if (bytes < 1024L) return "$bytes B"
    val kb = bytes / 1024.0
    if (kb < 1024.0) return String.format(Locale.US, "%.1f KB", kb)
    val mb = kb / 1024.0
    if (mb < 1024.0) return String.format(Locale.US, "%.1f MB", mb)
    return String.format(Locale.US, "%.2f GB", mb / 1024.0)
}

private fun formatEta(seconds: Long): String = when {
    seconds < 60L -> "${seconds}s left"
    seconds < 3600L -> "${seconds / 60L}m left"
    else -> "${seconds / 3600L}h ${(seconds % 3600L) / 60L}m left"
}
