# Native Android Integration (`UniversalUpdater` Phase 4)

This guide covers integrating the native Android SDK (`android/universal-updater`), optional Jetpack Compose components (`android/universal-updater-compose`), and the shared Rust JNI bridge (`crates/universal-updater-jni`).

All update intelligence — SemVer comparison, release-channel selection, Ed25519 manifest verification, anti-replay/downgrade protection, HTTPS streaming/resumable downloads, SHA-256 verification, the 14-state lifecycle machine, and durable session recovery — stays inside `crates/universal-updater-core`. Kotlin handles only Android lifecycle integration, WorkManager scheduling, `StatFs` storage queries, encrypted anti-replay persistence, permission-aware notifications, and authorized `PackageInstaller.Session` handoff.

## 1. Requirements

- Android `minSdk = 26`, `compileSdk = 35`, `targetSdk = 35`
- JDK 17, Gradle 8.11+ (AGP `8.7.3`, Kotlin `2.1.0`)
- Rust stable toolchain with Android targets and `cargo-ndk` + Android NDK (e.g., `r27c`) to build `.so` libraries

## 2. Build Native JNI Libraries

Supported ABIs (matching `ndk.abiFilters` in `android/universal-updater/build.gradle.kts`):

- `arm64-v8a` (`aarch64-linux-android`)
- `armeabi-v7a` (`armv7-linux-androideabi`)
- `x86_64` (`x86_64-linux-android`)
- `x86` (`i686-linux-android`)

Install targets and run the build script:

```bash
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android i686-linux-android
cargo install cargo-ndk --locked
export ANDROID_NDK_HOME=/path/to/android-ndk
bash scripts/build-android-jni.sh
```

Outputs are written to:

```text
android/universal-updater/src/main/jniLibs/<abi>/libuniversal_updater_jni.so
```

## 3. Gradle Setup

Include `:universal-updater` (and optionally `:universal-updater-compose`) from `android/` in your host project's `settings.gradle.kts`, then add dependencies:

```kotlin
dependencies {
    implementation(project(":universal-updater"))
    // Optional Material 3 Compose UI components (no branding hardcoded):
    implementation(project(":universal-updater-compose"))
}
```

The core library declares `consumer-rules.pro` automatically so R8/ProGuard preserves `io.universalupdater.bridge.JniRustBridge` and its native methods without extra host configuration.

`android/universal-updater` ships **no** Jetpack Compose dependency.

## 4. Permissions & Manifest

`android/universal-updater/src/main/AndroidManifest.xml` contributes:

- `INTERNET` and `ACCESS_NETWORK_STATE` (update checks and downloads)
- `POST_NOTIFICATIONS` (optional; runtime-checked on Android 13+ / API 33+)
- `REQUEST_INSTALL_PACKAGES` (required to launch the system `PackageInstaller` confirmation sheet)
- Non-exported `UpdaterFileProvider` scoped strictly to `files/universal_updater/verified/` via `universal_updater_file_paths.xml`
- Non-exported `InstallResultReceiver` handling `PackageInstaller` status callbacks

No silent install APIs, root access, hidden APIs, or accessibility automation are used.

## 5. Initialization

Initialize once from `Application.onCreate`:

```kotlin
val updater = UniversalUpdater.initialize(
    context = this,
    config = UpdaterConfig(
        appId = packageName,
        installedVersion = BuildConfig.VERSION_NAME,
        githubProvider = GitHubProviderConfig(
            owner = "your-org",
            repo = "your-app",
        ),
        channel = ReleaseChannel.STABLE,
        requireSignedManifest = true,
        trustedKeys = listOf(
            TrustedKey(
                keyId = "prod-2026-01",
                publicKeyHex = "<64-char-ed25519-public-key-hex>",
            ),
        ),
        notifications = NotificationConfig(
            enabled = true,
            progressThrottleMillis = 750L,
        ),
    ),
)
```

Call `updater.recoverSessions()` from a coroutine scope on startup to restore paused or verified sessions after process death and revalidate staged artifacts against the Rust core.

## 6. Checking, Observing State, & Downloading

```kotlin
lifecycleScope.launch {
    updater.observeUpdateState().collect { state -> /* 14 explicit states */ }
}
lifecycleScope.launch {
    updater.observeDownloadProgress().collect { progress ->
        // progress.percentage stays < 100.0 until status == DownloadStatus.VERIFIED
    }
}
lifecycleScope.launch {
    updater.observeEvents().collect { event -> /* ordered UpdaterEvent stream */ }
}

val result = updater.checkForUpdates()
if (result.updateAvailable) {
    val artifact = updater.startDownload() // streams, verifies SHA-256, stages artifact
    // updater.pauseDownload()
    // updater.resumeDownload()
    // updater.cancelUpdate("user cancelled")
}
```

Switching release channels:

```kotlin
updater.setChannel(ReleaseChannel.PRERELEASE)
```

## 7. Background Scheduling (WorkManager)

```kotlin
updater.scheduleAutomaticChecks(
    CheckScheduleConfig(
        intervalMinutes = 360L, // clamped to >= 15 minutes
        networkType = UpdateNetworkType.UNMETERED,
        requiresBatteryNotLow = true,
        requiresStorageNotLow = true,
        duplicatePolicy = DuplicateWorkPolicy.KEEP,
    ),
)

// To disable:
updater.cancelAutomaticChecks()
```

`UpdateCheckWorker` runs `recoverSessions()` and `checkForUpdates()`, returning `Result.retry()` only when the Rust core flags the error as retryable. It never installs APKs silently.

## 8. Notifications

Notifications are completely optional and degrade silently to a no-op when:

- `NotificationConfig.enabled` is `false`
- Android 13+ (API 33+) `POST_NOTIFICATIONS` permission is not granted

Channels created on API 26+:

- `universal_updater_status` (`IMPORTANCE_DEFAULT`)
- `universal_updater_progress` (`IMPORTANCE_LOW`, silent, throttled)

All notification `PendingIntent`s use `FLAG_IMMUTABLE`. Credentials, tokens, and local paths are never included in notification text.

## 9. Authorized APK Installation Handoff

```kotlin
if (!updater.canRequestPackageInstalls()) {
    updater.openUnknownSourcesSettings()
    return
}
val outcome = updater.beginInstallation()
```

Before opening a `PackageInstaller.Session`, `ApkInstaller` verifies:

1. Host app holds "Install unknown apps" permission.
2. Artifact resides strictly inside app-private updater storage.
3. Exact file size and canonical lowercase SHA-256 digest match the Rust-verified artifact.
4. APK archive package name matches `context.packageName`.
5. Signing certificate digests overlap with the installed application (when `verifyPackageCertificate = true`).

Android displays the system installation confirmation UI via `InstallResultReceiver`. `STATUS_FAILURE_ABORTED` maps to `InstallOutcome.Cancelled`.

## 10. Optional Jetpack Compose Components

From `io.universalupdater.compose`:

- `UpdateAvailableCard(update, onDownloadClick, onDismissClick, downloadEnabled)`
- `DownloadProgressIndicator(progress, onPauseClick, onResumeClick, onCancelClick)`
- `UpdateStatusIndicator(state)`
- `UpdateErrorView(error, onRetryClick, onDismissClick)` (shows Retry only when `error.retryable`)

All components consume `MaterialTheme.colorScheme` / `MaterialTheme.typography` for automatic light/dark adaptation and carry accessibility semantics (`heading`, `liveRegion`, `contentDescription`).

## 11. Anti-Replay & Storage

- `AndroidStorage` stores downloads and verified artifacts under app-private `filesDir/universal_updater/{downloads,verified}/`.
- Available storage is queried via `StatFs` and passed to Rust's `DynamicStorageSpaceChecker` before downloads.
- Anti-replay state is persisted in `EncryptedSharedPreferences` (`androidx.security:security-crypto`) with `MODE_PRIVATE` fallback if the Keystore is unavailable.

## 12. API Summary

| Symbol | Purpose |
| --- | --- |
| `UniversalUpdater.initialize(context, config)` | Initializes global singleton backed by Rust JNI |
| `checkForUpdates()` / `checkWithManifest(json)` | Checks provider or signed manifest |
| `startDownload()` / `pauseDownload()` / `resumeDownload()` / `cancelUpdate()` | Coordinates streaming verified downloads |
| `setChannel(channel)` | Switches between `STABLE` and `PRERELEASE` |
| `observeUpdateState()` / `observeDownloadProgress()` / `observeEvents()` / `observeLastError()` | Reactive `StateFlow` / `SharedFlow` streams |
| `recoverSessions()` / `cleanupExpiredSessions()` | Post-process-death recovery and housekeeping |
| `scheduleAutomaticChecks(config)` / `cancelAutomaticChecks()` | WorkManager periodic background scheduling |
| `canRequestPackageInstalls()` / `openUnknownSourcesSettings()` / `beginInstallation()` | Official `PackageInstaller.Session` handoff |

## 13. Troubleshooting

- **`NATIVE_INIT: failed to load native library 'universal_updater_jni'`**: Confirm `.so` files exist for the device ABI under `android/universal-updater/src/main/jniLibs/<abi>/` and were built with `bash scripts/build-android-jni.sh`.
- **`INSTALL_PERMISSION_REQUIRED`**: Call `openUnknownSourcesSettings()` so the user can allow installs from the host app.
- **`INSTALL_REJECTED: signing certificate does not match`**: Sign the update APK with the same keystore (or rotation lineage) as the installed app.
- **`INSUFFICIENT_STORAGE`**: Free device space; `StatFs` reported fewer bytes than required for the download + safety margin.
- **No Gradle wrapper in repo**: Run `gradle wrapper` inside `android/` (or use `gradle` directly as CI does via `gradle/actions/setup-gradle@v4`).
