//! Phase 10 independent security audit regression tests (desktop crate).
//!
//! Covers confirmed findings:
//! - SEC-009: `verify_artifact_integrity_before_handoff` rejects filename mismatch.
//! - SEC-011: Expanded Windows Task Scheduler shell/script blocklist and
//!            `--app-name=<value>` formatting in `build_notify_send_args`.
//! - SEC-012: `UserAuthorization` deserialization enforces non-empty summary when confirmed.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::Utc;
use universal_updater_core::{
    Architecture, Platform, PlatformTarget, SessionId, VerifiedUpdateArtifact, Version, sha256_hex,
};
use universal_updater_desktop::{
    DesktopErrorKind, NotificationRequest, NotificationUrgency, ScheduleConfig, UserAuthorization,
    build_notify_send_args, build_task_scheduler_xml, verify_artifact_integrity_before_handoff,
};

static COUNTER: AtomicU64 = AtomicU64::new(1);

fn unique_temp_dir(label: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("uu-desktop-p10-{label}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[tokio::test]
async fn sec009_handoff_verification_rejects_descriptor_filename_mismatch() {
    let root = unique_temp_dir("filename-mismatch");
    let payload = b"verified-desktop-artifact-bytes";
    let actual_path = root.join("actual-update.deb");
    std::fs::write(&actual_path, payload).unwrap();

    let artifact = VerifiedUpdateArtifact {
        session_id: SessionId::generate("com.example.desktop", 1),
        target: PlatformTarget::new(Platform::Linux, Architecture::X86_64),
        version: Version::parse("2.0.0").unwrap(),
        filename: "different-name.deb".to_owned(),
        path: actual_path,
        size: payload.len() as u64,
        sha256: sha256_hex(payload),
        manifest_sequence: 1,
        mandatory: false,
        release_notes: None,
        verified_at: Utc::now(),
    };

    let err = verify_artifact_integrity_before_handoff(&artifact, &root)
        .await
        .unwrap_err();
    assert_eq!(err.kind(), DesktopErrorKind::HandoffRejected);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn sec011_task_scheduler_blocks_extended_interpreters_and_notify_send_joins_app_name() {
    for exe in [
        r"C:\Windows\System32\cmd",
        r"C:\Windows\System32\cmd.exe",
        r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell",
        r"C:\Windows\System32\mshta.exe",
        r"C:\Windows\System32\rundll32.exe",
        r"C:\Windows\System32\regsvr32.exe",
        r"C:\Windows\System32\msiexec.exe",
    ] {
        let cfg = ScheduleConfig {
            task_name: "update-check".to_owned(),
            executable_path: PathBuf::from(exe),
            arguments: vec![],
            interval: Duration::from_secs(3600),
            description: "check".to_owned(),
            skip_on_battery: false,
            dry_run: true,
        };
        assert!(
            build_task_scheduler_xml(&cfg).is_err(),
            "SEC-011 regression: interpreter '{exe}' must be blocked"
        );
    }

    let args = build_notify_send_args(&NotificationRequest {
        app_name: "ExampleApp".to_owned(),
        title: "Update".to_owned(),
        body: "Ready".to_owned(),
        version: None,
        urgency: NotificationUrgency::Normal,
        timeout: None,
    })
    .unwrap();
    assert!(
        args.contains(&"--app-name=ExampleApp".to_owned()),
        "SEC-011 regression: expected joined --app-name flag, got {args:?}"
    );
}

#[test]
fn sec012_user_authorization_deserialization_enforces_summary_invariant() {
    assert!(
        serde_json::from_str::<UserAuthorization>(r#"{"confirmed":true,"summary":""}"#).is_err()
    );
    assert!(
        serde_json::from_str::<UserAuthorization>(r#"{"confirmed":true,"summary":"   "}"#).is_err()
    );

    let ok = serde_json::from_str::<UserAuthorization>(
        r#"{"confirmed":true,"summary":"User clicked Install Update"}"#,
    )
    .unwrap();
    assert!(ok.confirmed_by_user());

    let denied = serde_json::from_str::<UserAuthorization>(r#"{"confirmed":false,"summary":""}"#)
        .unwrap();
    assert!(!denied.confirmed_by_user());
}
