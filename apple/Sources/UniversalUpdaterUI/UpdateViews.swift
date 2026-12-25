import Foundation
import UniversalUpdater

/// Pure presentation helpers shared between SwiftUI views and unit tests
/// (testable on every platform, including non-SwiftUI environments).
public enum UpdatePresentationFormatters {
    public static func statusLabel(for state: UpdateState) -> String {
        switch state {
        case .idle: return "Idle"
        case .checking: return "Checking for updates"
        case .updateAvailable: return "Update available"
        case .upToDate: return "Up to date"
        case .downloading: return "Downloading update"
        case .downloadPaused: return "Download paused"
        case .downloaded: return "Download complete"
        case .verifying: return "Verifying update"
        case .verified: return "Update verified"
        case .readyForInstallation: return "Ready to install"
        case .installationPending: return "Waiting for installation"
        case .completed: return "Update installed"
        case .failed: return "Update failed"
        case .cancelled: return "Update cancelled"
        }
    }

    public static func downloadStatusLabel(for status: DownloadStatus) -> String {
        switch status {
        case .queued: return "Preparing download"
        case .downloading: return "Downloading"
        case .paused: return "Paused"
        case .retrying: return "Retrying download"
        case .verifying: return "Verifying integrity"
        case .verified: return "Verified"
        case .failed: return "Download failed"
        case .cancelled: return "Download cancelled"
        }
    }

    /// Returns a clamped display percentage strictly below `100.0` until `status == .verified`.
    public static func displayPercentage(for progress: DownloadProgress) -> Double? {
        if progress.status == .verified {
            return 100.0
        }
        if let pct = progress.percentage {
            return min(max(pct, 0.0), 99.9)
        }
        if let total = progress.totalBytes, total > 0 {
            return min(max((Double(progress.bytesDownloaded) / Double(total)) * 100.0, 0.0), 99.9)
        }
        return nil
    }

    public static func formatBytes(_ bytes: UInt64) -> String {
        let formatter = ByteCountFormatter()
        formatter.countStyle = .file
        return formatter.string(fromByteCount: Int64(min(bytes, UInt64(Int64.max))))
    }

    public static func formatETA(_ seconds: UInt64) -> String {
        if seconds < 60 { return "\(seconds)s left" }
        if seconds < 3600 { return "\(seconds / 60)m left" }
        return "\(seconds / 3600)h \((seconds % 3600) / 60)m left"
    }
}

#if canImport(SwiftUI)
import SwiftUI

/// Optional SwiftUI card describing an available update.
/// Adapts automatically to light and dark appearance with no hardcoded branding.
@available(iOS 15.0, macOS 12.0, *)
public struct UpdateAvailableView: View {
    public let update: AvailableUpdate
    public let primaryActionTitle: String
    public let onPrimaryAction: () -> Void
    public let onDismiss: (() -> Void)?
    public let isActionEnabled: Bool

    public init(
        update: AvailableUpdate,
        primaryActionTitle: String = "Update",
        isActionEnabled: Bool = true,
        onPrimaryAction: @escaping () -> Void,
        onDismiss: (() -> Void)? = nil
    ) {
        self.update = update
        self.primaryActionTitle = primaryActionTitle
        self.isActionEnabled = isActionEnabled
        self.onPrimaryAction = onPrimaryAction
        self.onDismiss = onDismiss
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .firstTextBaseline) {
                Text("Version \(update.version)")
                    .font(.headline)
                    .accessibilityAddTraits(.isHeader)
                Spacer()
                if update.mandatory {
                    Text("Required")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.red)
                }
            }

            if let size = update.assetSize, size > 0 {
                Text(UpdatePresentationFormatters.formatBytes(size))
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }

            if let notes = update.releaseNotes, !notes.isEmpty {
                Text(notes)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }

            HStack {
                Spacer()
                if !update.mandatory, let onDismiss {
                    Button("Later", action: onDismiss)
                        .buttonStyle(.bordered)
                }
                Button(primaryActionTitle, action: onPrimaryAction)
                    .buttonStyle(.borderedProminent)
                    .disabled(!isActionEnabled)
            }
        }
        .padding()
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(
            update.mandatory
                ? "Required update \(update.version) available"
                : "Update \(update.version) available"
        )
    }
}

/// Optional SwiftUI download progress view.
/// Determinate progress remains strictly below 100% until verification succeeds.
@available(iOS 15.0, macOS 12.0, *)
public struct DownloadProgressView: View {
    public let progress: DownloadProgress
    public let onPause: (() -> Void)?
    public let onResume: (() -> Void)?
    public let onCancel: (() -> Void)?

    public init(
        progress: DownloadProgress,
        onPause: (() -> Void)? = nil,
        onResume: (() -> Void)? = nil,
        onCancel: (() -> Void)? = nil
    ) {
        self.progress = progress
        self.onPause = onPause
        self.onResume = onResume
        self.onCancel = onCancel
    }

    public var body: some View {
        let pct = UpdatePresentationFormatters.displayPercentage(for: progress)
        let statusLabel = UpdatePresentationFormatters.downloadStatusLabel(for: progress.status)

        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text(statusLabel)
                    .font(.subheadline.weight(.medium))
                Spacer()
                Text(
                    pct.map { "\(Int($0))%" }
                        ?? UpdatePresentationFormatters.formatBytes(progress.bytesDownloaded)
                )
                .font(.caption.monospacedDigit())
                .foregroundStyle(.secondary)
            }

            if let pct {
                ProgressView(value: pct / 100.0)
                    .progressViewStyle(.linear)
            } else {
                ProgressView()
                    .progressViewStyle(.linear)
            }

            let meta = metaDescription()
            if !meta.isEmpty {
                Text(meta)
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }

            if hasActions {
                HStack {
                    Spacer()
                    if progress.status == .downloading, let onPause {
                        Button("Pause", action: onPause)
                            .buttonStyle(.bordered)
                    }
                    if progress.status == .paused, let onResume {
                        Button("Resume", action: onResume)
                            .buttonStyle(.borderedProminent)
                    }
                    if isCancellable, let onCancel {
                        Button("Cancel", role: .cancel, action: onCancel)
                            .buttonStyle(.bordered)
                    }
                }
            }
        }
        .padding()
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(statusLabel)
        .accessibilityValue(pct.map { "\(Int($0)) percent" } ?? "in progress")
    }

    private var isCancellable: Bool {
        progress.status == .queued
            || progress.status == .downloading
            || progress.status == .paused
            || progress.status == .retrying
    }

    private var hasActions: Bool {
        (progress.status == .downloading && onPause != nil)
            || (progress.status == .paused && onResume != nil)
            || (isCancellable && onCancel != nil)
    }

    private func metaDescription() -> String {
        var parts: [String] = []
        if let total = progress.totalBytes, total > 0 {
            let dl = UpdatePresentationFormatters.formatBytes(progress.bytesDownloaded)
            let tot = UpdatePresentationFormatters.formatBytes(total)
            parts.append("\(dl) / \(tot)")
        }
        if let speed = progress.speedBytesPerSec, speed > 0 {
            parts.append("\(UpdatePresentationFormatters.formatBytes(speed))/s")
        }
        if let eta = progress.etaSeconds {
            parts.append(UpdatePresentationFormatters.formatETA(eta))
        }
        return parts.joined(separator: " · ")
    }
}

/// Optional SwiftUI status indicator mapping all 14 `UpdateState` values.
@available(iOS 15.0, macOS 12.0, *)
public struct UpdateStatusView: View {
    public let state: UpdateState

    public init(state: UpdateState) {
        self.state = state
    }

    public var body: some View {
        let label = UpdatePresentationFormatters.statusLabel(for: state)
        HStack(spacing: 8) {
            if state.isBusy {
                ProgressView()
                    .controlSize(.small)
            }
            Text(label)
                .font(.subheadline)
                .foregroundStyle(foregroundColor)
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("Update status: \(label)")
    }

    private var foregroundColor: Color {
        switch state {
        case .failed: return .red
        case .verified, .readyForInstallation, .completed: return .accentColor
        default: return .secondary
        }
    }
}

/// Optional SwiftUI error view rendering Retry strictly when `error.isRetryable` is `true`.
@available(iOS 15.0, macOS 12.0, *)
public struct UpdateErrorView: View {
    public let error: UpdaterError
    public let onRetry: (() -> Void)?
    public let onDismiss: (() -> Void)?

    public init(
        error: UpdaterError,
        onRetry: (() -> Void)? = nil,
        onDismiss: (() -> Void)? = nil
    ) {
        self.error = error
        self.onRetry = onRetry
        self.onDismiss = onDismiss
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Update unsuccessful")
                .font(.headline)
                .foregroundStyle(.red)
                .accessibilityAddTraits(.isHeader)

            Text(error.message)
                .font(.subheadline)
                .foregroundStyle(.primary)

            if (error.isRetryable && onRetry != nil) || onDismiss != nil {
                HStack {
                    Spacer()
                    if let onDismiss {
                        Button("Dismiss", action: onDismiss)
                            .buttonStyle(.bordered)
                    }
                    if error.isRetryable, let onRetry {
                        Button("Retry", action: onRetry)
                            .buttonStyle(.borderedProminent)
                    }
                }
            }
        }
        .padding()
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Update error: \(error.message)")
    }
}
#endif
