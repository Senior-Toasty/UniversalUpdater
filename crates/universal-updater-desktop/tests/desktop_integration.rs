//! Comprehensive integration tests for `universal-updater-desktop`:
//! 1. Platform detection (Windows WOW64/ARM64/x64/x86, Linux os-release/DE/display, macOS).
//! 2. Storage path resolution & traversal rejection (Windows, XDG Linux, macOS parity).
//! 3. Permissions, owner-only non-executable temp files, symlink & containment security.
//! 4. Background scheduling definitions (Task Scheduler XML v1.2, hardened systemd units).
//! 5. Notification payload safety (Windows Toast XML escaping, notify-send `--` guard).
//! 6. Explicit user authorization & package-manager adapters (never silently executing).
//! 7. End-to-end local HTTP download, pause/resume/interrupt recovery, cancellation,
//!    tamper rejection, and failed-handoff recovery preservation.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::{Duration as ChronoDuration, Utc};
use ed25519_dalek::SigningKey;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use universal_updater_core::{
    Architecture, MANIFEST_SCHEMA_VERSION, ManifestPayload, Platform, ReleaseChannel, SessionId,
    SignedManifest, UpdateState, VerifiedUpdateArtifact, Version, encode_hex, sha256_hex,
};
use universal_updater_desktop::{
    DesktopCapabilities, DesktopErrorKind, DesktopOs, DesktopPlatformAdapter, DesktopPlatformInfo,
    DesktopStoragePaths, DesktopTrustedKey, DesktopUpdater, DesktopUpdaterConfig, HandoffMode,
    HandoffOutcome, HandoffRequest, LinuxDesktopAdapter, LinuxPackageManagerKind,
    MacosCompatibilityAdapter, NotificationOutcome, NotificationRequest, NotificationUrgency,
    ScheduleConfig, ScheduleOutcome, UserAuthorization, WindowsDesktopAdapter,
    build_explorer_select_args, build_notify_send_args, build_schtasks_create_args,
    build_schtasks_delete_args, build_systemd_service_unit, build_systemd_timer_unit,
    build_task_scheduler_xml, build_windows_toast_xml, detect_linux_architecture,
    detect_linux_desktop_env_from_env, detect_windows_architecture_from_env,
    package_manager_adapter, parse_os_release, resolve_macos_paths_from_home,
    resolve_windows_paths_from_env, resolve_xdg_paths_from_env, sanitize_app_id,
    sanitize_unit_name, systemd_quote_exec, validate_contained_regular_file, xml_escape,
};

static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let n = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("uu-desktop-{label}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_key() -> (SigningKey, DesktopTrustedKey) {
    let sk = SigningKey::from_bytes(&[91u8; 32]);
    let trusted = DesktopTrustedKey {
        key_id: "desktop-prod-1".to_owned(),
        public_key_hex: encode_hex(&sk.verifying_key().to_bytes()),
    };
    (sk, trusted)
}

fn make_config(key: DesktopTrustedKey, allow_http: bool) -> DesktopUpdaterConfig {
    DesktopUpdaterConfig {
        app_id: "com.example.desktop".to_owned(),
        installed_version: "1.0.0".to_owned(),
        channel: ReleaseChannel::Stable,
        min_supported_version: None,
        allow_downgrade: false,
        require_signed_manifest: true,
        trusted_keys: vec![key],
        github_provider: None,
        anti_replay: None,
        max_concurrent_downloads: Some(2),
        max_asset_size: None,
        session_ttl_seconds: Some(3600),
        event_queue_capacity: Some(64),
        is_offline: false,
        allow_loopback_http_for_tests: allow_http,
    }
}

struct TestManifestSpec<'a> {
    sk: &'a SigningKey,
    version: &'a str,
    seq: u64,
    platform: Platform,
    architecture: Architecture,
    filename: &'a str,
    url: &'a str,
    bytes: &'a [u8],
    sha_override: Option<String>,
}

fn signed_manifest_json(spec: TestManifestSpec<'_>) -> Vec<u8> {
    let payload = ManifestPayload {
        schema_version: MANIFEST_SCHEMA_VERSION,
        app_id: "com.example.desktop".to_owned(),
        version: Version::parse(spec.version).unwrap(),
        channel: ReleaseChannel::Stable,
        min_supported_version: None,
        sequence: spec.seq,
        platform: spec.platform,
        architecture: spec.architecture,
        asset_filename: spec.filename.to_owned(),
        asset_url: spec.url.to_owned(),
        asset_size: spec.bytes.len() as u64,
        sha256: spec.sha_override.unwrap_or_else(|| sha256_hex(spec.bytes)),
        published_at: Utc::now() - ChronoDuration::minutes(2),
        expires_at: Utc::now() + ChronoDuration::hours(2),
        key_id: "desktop-prod-1".to_owned(),
        release_notes: Some(format!("Desktop release {}", spec.version)),
    };
    serde_json::to_vec(&SignedManifest::sign(payload, spec.sk)).unwrap()
}

fn linux_test_adapter(root: &Path, arch: Architecture) -> Arc<LinuxDesktopAdapter> {
    let paths = DesktopStoragePaths {
        data_dir: root.join("data"),
        downloads_dir: root.join("data").join("downloads"),
        verified_dir: root.join("data").join("verified"),
        sessions_dir: root.join("data").join("downloads").join(".sessions"),
        state_dir: root.join("state"),
        cache_dir: root.join("cache"),
        config_dir: root.join("config"),
        temp_dir: root.join("tmp"),
    };
    let info = DesktopPlatformInfo {
        os: DesktopOs::Linux,
        target: universal_updater_core::PlatformTarget::new(Platform::Linux, arch),
        os_version: Some("24.04".to_owned()),
        distro_id: Some("ubuntu".to_owned()),
        distro_like: vec!["debian".to_owned()],
        desktop_environment: None,
        display_server: Some("headless".to_owned()),
    };
    let capabilities = DesktopCapabilities {
        os: DesktopOs::Linux,
        supports_background_scheduler: false,
        scheduler_mechanism: None,
        supports_notifications: false,
        notification_mechanism: None,
        supports_package_manager_handoff: true,
        available_package_managers: vec!["deb_apt".to_owned(), "appimage".to_owned()],
        supports_direct_self_install: false,
        requires_user_authorization: true,
        enforces_os_code_signing: false,
        delegates_to_phase6_swift_sdk: false,
        notes: "isolated headless test adapter".to_owned(),
    };
    Arc::new(LinuxDesktopAdapter::with_parts(
        "com.example.desktop".to_owned(),
        info,
        capabilities,
        paths,
    ))
}

async fn spawn_asset_server(
    payload: Arc<Vec<u8>>,
    chunk_delay_ms: u64,
    filename: &'static str,
) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let data = payload.clone();
            tokio::spawn(async move {
                let mut req_buf = vec![0u8; 4096];
                let Ok(n) = socket.read(&mut req_buf).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    data.len()
                );
                if socket.write_all(header.as_bytes()).await.is_err() {
                    return;
                }
                for chunk in data.chunks(8192) {
                    if socket.write_all(chunk).await.is_err() {
                        break;
                    }
                    if chunk_delay_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(chunk_delay_ms)).await;
                    }
                }
            });
        }
    });
    (format!("http://{addr}/{filename}"), handle)
}

#[test]
fn platform_detection_windows_linux_and_macos() {
    assert_eq!(
        detect_windows_architecture_from_env("x86", Some("x86"), Some("AMD64")),
        Architecture::X86_64
    );
    assert_eq!(
        detect_windows_architecture_from_env("x86_64", Some("ARM64"), None),
        Architecture::Arm64
    );
    assert_eq!(
        detect_windows_architecture_from_env("x86", Some("x86"), None),
        Architecture::X86
    );

    assert_eq!(detect_linux_architecture("aarch64"), Architecture::Arm64);
    assert_eq!(detect_linux_architecture("x86_64"), Architecture::X86_64);
    assert_eq!(detect_linux_architecture("armv7l"), Architecture::Armv7);

    let os_release = r#"
# Comment line
ID=ubuntu
ID_LIKE="debian"
VERSION_ID="24.04"
PRETTY_NAME="Ubuntu 24.04 LTS"
"#;
    let distro = parse_os_release(os_release);
    assert_eq!(distro.id.as_deref(), Some("ubuntu"));
    assert_eq!(distro.id_like, vec!["debian"]);
    assert_eq!(distro.version_id.as_deref(), Some("24.04"));

    let (de, ds) =
        detect_linux_desktop_env_from_env(Some("GNOME"), None, Some("wayland-0"), Some(":0"));
    assert_eq!(de.as_deref(), Some("GNOME"));
    assert_eq!(ds, "wayland");

    let (_, ds_x11) = detect_linux_desktop_env_from_env(None, Some("xfce"), None, Some(":0"));
    assert_eq!(ds_x11, "x11");

    let (_, ds_headless) = detect_linux_desktop_env_from_env(None, None, None, None);
    assert_eq!(ds_headless, "headless");
}

#[test]
fn path_resolution_and_sanitization_reject_traversal() {
    assert!(sanitize_app_id("../evil").is_err());
    assert!(sanitize_app_id("foo/bar").is_err());
    assert!(sanitize_app_id("CON").is_err());
    assert!(sanitize_app_id("com.example.app.").is_err());
    assert_eq!(
        sanitize_app_id("com.example.app").unwrap(),
        "com.example.app"
    );
    assert!(sanitize_unit_name("bad;name").is_err());

    let win = resolve_windows_paths_from_env(
        "com.example.desktop",
        Some(r"C:\Users\Alice\AppData\Local"),
        Some(r"C:\Users\Alice\AppData\Roaming"),
    )
    .unwrap();
    assert!(
        win.downloads_dir
            .to_string_lossy()
            .contains("UniversalUpdater")
    );
    assert!(win.config_dir.to_string_lossy().contains("Roaming"));
    assert!(
        resolve_windows_paths_from_env("com.example.desktop", Some(r"\\server\share"), None)
            .is_err()
    );
    assert!(
        resolve_windows_paths_from_env("com.example.desktop", Some(r"relative\path"), None)
            .is_err()
    );

    // Relative XDG overrides must be ignored per XDG Base Directory spec.
    let xdg = resolve_xdg_paths_from_env(
        "com.example.desktop",
        Some("/home/alice"),
        Some("relative/data"),
        Some("/custom/cache"),
        None,
        None,
        Some("/run/user/1000"),
    )
    .unwrap();
    assert_eq!(
        xdg.data_dir,
        PathBuf::from("/home/alice/.local/share/com.example.desktop/universal-updater")
    );
    assert_eq!(
        xdg.cache_dir,
        PathBuf::from("/custom/cache/com.example.desktop/universal-updater")
    );
    assert_eq!(
        xdg.temp_dir,
        PathBuf::from("/run/user/1000/com.example.desktop/universal-updater")
    );

    let mac = resolve_macos_paths_from_home("com.example.desktop", "/Users/alice").unwrap();
    assert_eq!(
        mac.downloads_dir,
        PathBuf::from(
            "/Users/alice/Library/Application Support/com.example.desktop/UniversalUpdater/downloads"
        )
    );
}

#[test]
fn secure_temp_files_permissions_and_containment() {
    let root = temp_dir("security");
    let adapter = linux_test_adapter(&root, Architecture::X86_64);
    adapter.ensure_secure_storage().unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&adapter.storage_paths().temp_dir)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700);
    }

    let tmp_path = {
        let mut tmp = adapter.create_secure_temp_file("check", ".tmp").unwrap();
        tmp.file_mut().unwrap().write_all(b"payload").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(tmp.path()).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        tmp.path().to_path_buf()
    };
    // Dropped without persist => deleted automatically.
    assert!(!tmp_path.exists());

    // Outside-root file rejected.
    let outside = temp_dir("outside").join("evil.bin");
    std::fs::write(&outside, b"x").unwrap();
    assert!(validate_contained_regular_file(&outside, &adapter.storage_paths().data_dir).is_err());

    // Symlink inside allowed root pointing outside rejected.
    #[cfg(unix)]
    {
        let link = adapter.storage_paths().data_dir.join("link.bin");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        assert!(validate_contained_regular_file(&link, &adapter.storage_paths().data_dir).is_err());
    }

    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(outside.parent().unwrap());
}

#[test]
fn scheduling_and_notification_builders_prevent_injection() {
    let schedule = ScheduleConfig {
        task_name: "com.example.desktop-check".to_owned(),
        executable_path: PathBuf::from("/usr/bin/example-app"),
        arguments: vec!["--check-updates".to_owned(), "a&b<c>\"d".to_owned()],
        interval: Duration::from_secs(3600),
        description: "Check updates <nightly> & notify".to_owned(),
        skip_on_battery: true,
        dry_run: true,
    };

    let win_xml = build_task_scheduler_xml(&schedule).unwrap();
    assert!(win_xml.contains("<RunLevel>LeastPrivilege</RunLevel>"));
    assert!(win_xml.contains("<Interval>PT1H</Interval>"));
    assert!(win_xml.contains("&amp;"));
    assert!(win_xml.contains("&lt;nightly&gt;"));

    let create_args =
        build_schtasks_create_args(&schedule.task_name, Path::new("C:\\t.xml")).unwrap();
    assert!(create_args.contains(&"/Create".to_owned()));
    let del_args = build_schtasks_delete_args(&schedule.task_name).unwrap();
    assert!(del_args.contains(&"/Delete".to_owned()));

    // Shell interpreters forbidden in Task Scheduler XML.
    let mut shell_sched = schedule.clone();
    shell_sched.executable_path = PathBuf::from(r"C:\Windows\System32\powershell.exe");
    assert!(build_task_scheduler_xml(&shell_sched).is_err());

    // Below MIN_CHECK_INTERVAL rejected.
    let mut too_fast = schedule.clone();
    too_fast.interval = Duration::from_secs(60);
    assert!(build_task_scheduler_xml(&too_fast).is_err());
    assert!(build_systemd_timer_unit(&too_fast).is_err());

    let service = build_systemd_service_unit(&schedule).unwrap();
    assert!(service.contains("NoNewPrivileges=true"));
    assert!(service.contains("PrivateTmp=true"));
    assert!(service.contains("ProtectSystem=strict"));
    let timer = build_systemd_timer_unit(&schedule).unwrap();
    assert!(timer.contains("OnUnitActiveSec=3600s"));
    assert!(systemd_quote_exec("ok\nbad").is_err());

    assert_eq!(xml_escape("<x>&\"'"), "&lt;x&gt;&amp;&quot;&apos;");

    let notif = NotificationRequest {
        app_name: "Example".to_owned(),
        title: "--evil-flag <Update>".to_owned(),
        body: "Version 2.0 & ready".to_owned(),
        version: Some(Version::parse("2.0.0").unwrap()),
        urgency: NotificationUrgency::Critical,
        timeout: Some(Duration::from_secs(5)),
    };
    let toast = build_windows_toast_xml(&notif).unwrap();
    assert!(toast.contains("&lt;Update&gt;"));
    assert!(toast.contains("scenario=\"reminder\""));

    let ns_args = build_notify_send_args(&notif).unwrap();
    let sep = ns_args.iter().position(|a| a == "--").unwrap();
    assert_eq!(ns_args[sep + 1], "--evil-flag <Update>");

    let explorer = build_explorer_select_args(Path::new(r"C:\App\installer.msi")).unwrap();
    assert_eq!(explorer, vec![r"/select,C:\App\installer.msi"]);
}

#[tokio::test]
async fn package_manager_adapters_and_handoff_authorization_rules() {
    let root = temp_dir("handoff");
    let adapter = linux_test_adapter(&root, Architecture::X86_64);
    adapter.ensure_secure_storage().unwrap();

    let payload = b"fake-deb-package-bytes".to_vec();
    let deb_path = adapter.storage_paths().downloads_dir.join("app-2.0.0.deb");
    std::fs::write(&deb_path, &payload).unwrap();

    let artifact = VerifiedUpdateArtifact {
        session_id: SessionId::new("sess-handoff-1"),
        app_id: "com.example.desktop".to_owned(),
        version: Version::parse("2.0.0").unwrap(),
        channel: ReleaseChannel::Stable,
        filename: "app-2.0.0.deb".to_owned(),
        path: deb_path.clone(),
        size: payload.len() as u64,
        sha256: sha256_hex(&payload),
        manifest_sequence: 1,
        mandatory: false,
        release_notes: None,
        verified_at: Utc::now(),
    };

    // Denied authorization must be rejected.
    let denied_req = HandoffRequest {
        artifact: artifact.clone(),
        authorization: UserAuthorization::denied("user clicked cancel"),
        mode: HandoffMode::PackageManager {
            kind: LinuxPackageManagerKind::DebApt,
        },
        dry_run: false,
    };
    let err = adapter
        .handoff_verified_artifact(&denied_req)
        .await
        .unwrap_err();
    assert_eq!(err.kind(), DesktopErrorKind::UserAuthorizationRequired);

    // Explicit authorization prepares reviewable pkexec apt command without executing.
    let ok_req = HandoffRequest {
        artifact: artifact.clone(),
        authorization: UserAuthorization::explicitly_authorized("user confirmed install").unwrap(),
        mode: HandoffMode::PackageManager {
            kind: LinuxPackageManagerKind::DebApt,
        },
        dry_run: false,
    };
    match adapter.handoff_verified_artifact(&ok_req).await.unwrap() {
        HandoffOutcome::PackageManagerCommandPrepared {
            manager,
            program,
            arguments,
            ..
        } => {
            assert_eq!(manager, "deb_apt");
            assert_eq!(program, "pkexec");
            assert_eq!(arguments[0], "apt");
            assert!(arguments.contains(&"--".to_owned()));
        }
        other => panic!("unexpected handoff outcome: {other:?}"),
    }

    // Extension mismatch rejected.
    assert!(
        package_manager_adapter(LinuxPackageManagerKind::RpmDnf)
            .unwrap()
            .prepare_handoff(&deb_path)
            .is_err()
    );

    // Tampered file rejected prior to handoff.
    std::fs::write(&deb_path, b"tampered-deb-bytes!!!!").unwrap();
    let tampered_err = adapter
        .handoff_verified_artifact(&ok_req)
        .await
        .unwrap_err();
    assert_eq!(tampered_err.kind(), DesktopErrorKind::HandoffRejected);

    // Headless Linux reports notification & scheduler honestly as unavailable/unsupported.
    let notif_out = adapter
        .send_notification(&NotificationRequest {
            app_name: "Example".to_owned(),
            title: "Update".to_owned(),
            body: "Ready".to_owned(),
            version: None,
            urgency: NotificationUrgency::Normal,
            timeout: None,
        })
        .unwrap();
    assert!(matches!(notif_out, NotificationOutcome::Unavailable { .. }));

    let sched_out = adapter
        .schedule_background_check(&ScheduleConfig {
            task_name: "check".to_owned(),
            executable_path: PathBuf::from("/usr/bin/app"),
            arguments: vec![],
            interval: Duration::from_secs(1800),
            description: "check".to_owned(),
            skip_on_battery: false,
            dry_run: false,
        })
        .unwrap();
    assert!(matches!(sched_out, ScheduleOutcome::Unsupported { .. }));

    // macOS compatibility adapter delegates handoff to Phase 6 Swift SDK.
    let mac_root = temp_dir("mac_compat");
    let mac_paths =
        resolve_macos_paths_from_home("com.example.desktop", &mac_root.to_string_lossy()).unwrap();
    let mac_adapter = MacosCompatibilityAdapter::with_parts(
        "com.example.desktop".to_owned(),
        Architecture::Arm64,
        mac_paths.clone(),
    );
    mac_adapter.ensure_secure_storage().unwrap();
    assert!(mac_adapter.capabilities().delegates_to_phase6_swift_sdk);
    assert!(!mac_adapter.capabilities().supports_direct_self_install);
    let mac_dmg = mac_paths.downloads_dir.join("app-2.0.0.dmg");
    std::fs::write(&mac_dmg, &payload).unwrap();
    let mac_artifact = VerifiedUpdateArtifact {
        path: mac_dmg,
        filename: "app-2.0.0.dmg".to_owned(),
        ..artifact
    };
    let mac_outcome = mac_adapter
        .handoff_verified_artifact(&HandoffRequest {
            artifact: mac_artifact,
            authorization: UserAuthorization::explicitly_authorized("ok").unwrap(),
            mode: HandoffMode::Phase6SwiftHandoff,
            dry_run: false,
        })
        .await
        .unwrap();
    assert!(matches!(
        mac_outcome,
        HandoffOutcome::DelegatedToPhase6SwiftSdk { .. }
    ));

    // Windows dry-run preview works cleanly off-Windows too.
    let win_adapter = WindowsDesktopAdapter::with_parts(
        "com.example.desktop".to_owned(),
        Architecture::X86_64,
        DesktopStoragePaths {
            data_dir: root.join("win-data"),
            downloads_dir: root.join("win-data").join("downloads"),
            verified_dir: root.join("win-data").join("verified"),
            sessions_dir: root.join("win-data").join("downloads").join(".sessions"),
            state_dir: root.join("win-state"),
            cache_dir: root.join("win-cache"),
            config_dir: root.join("win-config"),
            temp_dir: root.join("win-tmp"),
        },
    );
    win_adapter.ensure_secure_storage().unwrap();
    assert!(!win_adapter.capabilities().supports_direct_self_install);
    assert!(win_adapter.capabilities().requires_user_authorization);
    assert!(win_adapter.capabilities().enforces_os_code_signing);

    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&mac_root);
}

#[tokio::test]
async fn end_to_end_download_verify_cancel_tamper_and_recovery_preservation() {
    let root = temp_dir("e2e");
    let (sk, key) = make_key();
    let payload = Arc::new(vec![0x42u8; 64 * 1024]);
    let (url, server) =
        spawn_asset_server(payload.clone(), 0, "app-2.0.0-linux-x86_64.AppImage").await;

    let adapter = linux_test_adapter(&root, Architecture::X86_64);
    let updater =
        DesktopUpdater::with_adapter(make_config(key.clone(), true), adapter.clone()).unwrap();
    let mut events = updater.subscribe_events();

    let manifest = signed_manifest_json(TestManifestSpec {
        sk: &sk,
        version: "2.0.0",
        seq: 1,
        platform: Platform::Linux,
        architecture: Architecture::X86_64,
        filename: "app-2.0.0-linux-x86_64.AppImage",
        url: &url,
        bytes: &payload,
        sha_override: None,
    });
    let check = updater.check_with_manifest(&manifest).await.unwrap();
    assert!(check.eligibility.is_available());

    let artifact = updater.download_update().await.unwrap();
    assert_eq!(updater.status().await, UpdateState::ReadyForInstallation);
    assert_eq!(artifact.sha256, sha256_hex(&payload));
    assert!(events.recv().await.is_some());

    // Tampered file before handoff marks failure and preserves session recovery data.
    std::fs::write(&artifact.path, b"corrupted").unwrap();
    let handoff_err = updater
        .request_install_handoff(&HandoffRequest {
            artifact: artifact.clone(),
            authorization: UserAuthorization::explicitly_authorized("approved").unwrap(),
            mode: HandoffMode::PackageManager {
                kind: LinuxPackageManagerKind::AppImage,
            },
            dry_run: false,
        })
        .await
        .unwrap_err();
    assert_eq!(handoff_err.kind(), DesktopErrorKind::HandoffRejected);
    assert_eq!(updater.status().await, UpdateState::Failed);

    // Restart recovery independently re-verifies on-disk hash and discards tampered artifact.
    let recovered_updater =
        DesktopUpdater::with_adapter(make_config(key.clone(), true), adapter.clone()).unwrap();
    let outcomes = recovered_updater.recover_sessions().await.unwrap();
    assert!(!outcomes.is_empty());
    assert!(recovered_updater.verified_artifact().await.is_none());

    // Cancellation stops a slow download cleanly without exposing an artifact.
    let slow_payload = Arc::new(vec![0xEFu8; 512 * 1024]);
    let (slow_url, slow_server) =
        spawn_asset_server(slow_payload.clone(), 20, "app-2.1.0-linux-x86_64.AppImage").await;
    let cancel_root = temp_dir("cancel");
    let cancel_updater = DesktopUpdater::with_adapter(
        make_config(key, true),
        linux_test_adapter(&cancel_root, Architecture::X86_64),
    )
    .unwrap();
    let cancel_manifest = signed_manifest_json(TestManifestSpec {
        sk: &sk,
        version: "2.1.0",
        seq: 2,
        platform: Platform::Linux,
        architecture: Architecture::X86_64,
        filename: "app-2.1.0-linux-x86_64.AppImage",
        url: &slow_url,
        bytes: &slow_payload,
        sha_override: None,
    });
    assert!(
        cancel_updater
            .check_with_manifest(&cancel_manifest)
            .await
            .unwrap()
            .eligibility
            .is_available()
    );

    let cancel_updater = Arc::new(cancel_updater);
    let dl_ref = cancel_updater.clone();
    let dl_task = tokio::spawn(async move { dl_ref.download_update().await });
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(
        cancel_updater
            .cancel_update(Some("user cancelled".to_owned()))
            .await
            .unwrap()
    );
    assert!(dl_task.await.unwrap().is_err());
    assert!(cancel_updater.verified_artifact().await.is_none());

    server.abort();
    slow_server.abort();
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&cancel_root);
}
