/// Typed Dart contract mirroring `crates/universal-updater-flutter/src/api.rs`.
///
/// Deliberately contains **no** update, network, or cryptographic logic:
/// concrete implementations delegate strictly to the generated
/// `flutter_rust_bridge` v2 bindings under `lib/src/rust/`.

/// Release channel selector matching Rust `ReleaseChannel`.
enum ReleaseChannel { stable, prerelease }

/// Trusted Ed25519 verifying key pinned by the host application.
class TrustedKeyEntry {
  const TrustedKeyEntry({
    required this.keyId,
    required this.publicKeyHex,
  });

  final String keyId;
  final String publicKeyHex;
}

/// Initialization parameters passed to `create_updater`.
class UpdaterClientConfig {
  const UpdaterClientConfig({
    required this.appId,
    required this.installedVersion,
    required this.downloadDir,
    required this.trustedKeys,
    this.channel = ReleaseChannel.stable,
    this.allowDowngrade = false,
    this.requireSignedManifest = true,
  });

  final String appId;
  final String installedVersion;
  final String downloadDir;
  final List<TrustedKeyEntry> trustedKeys;
  final ReleaseChannel channel;
  final bool allowDowngrade;
  final bool requireSignedManifest;
}

/// Typed exception surfaced from `FlutterBridgeError`.
class UpdaterBridgeException implements Exception {
  const UpdaterBridgeException({
    required this.kind,
    required this.message,
    this.retryable = false,
  });

  final String kind;
  final String message;
  final bool retryable;

  @override
  String toString() => 'UpdaterBridgeException($kind, retryable=$retryable): $message';
}

/// Platform-independent interface implemented by generated FRB bindings.
abstract interface class UniversalUpdaterBridge {
  int createUpdater(UpdaterClientConfig config);
  bool disposeUpdater(int handle);
  void updateAvailableStorage(int handle, int availableBytes);
  void setOffline(int handle, bool offline);
  void setChannel(int handle, ReleaseChannel channel);
  bool cancelUpdate(int handle, {String? reason});
}
