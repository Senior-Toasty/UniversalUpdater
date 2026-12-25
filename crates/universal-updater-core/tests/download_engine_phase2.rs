//! Phase 2 comprehensive integration and unit tests for the secure download engine.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use universal_updater_core::{
    CancellationToken, DownloadConfig, DownloadEngine, DownloadProgress, DownloadRequest,
    DownloadStatus, ExistingFilePolicy, IntegrityFailurePolicy, RetryPolicy, StorageSpaceChecker,
    UpdateState, UpdateStateMachine, UpdaterError, UrlPolicy, discover_recoverable_downloads,
    sha256_hex,
};

fn unique_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("uu_p2_{label}_{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

struct ServerResponse {
    status: u16,
    reason: &'static str,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
    omit_content_length: bool,
    chunk_size: Option<usize>,
    chunk_delay: Option<Duration>,
    truncate_after: Option<usize>,
}

impl ServerResponse {
    fn ok(body: Vec<u8>) -> Self {
        Self {
            status: 200,
            reason: "OK",
            headers: vec![("Content-Type", "application/octet-stream".to_owned())],
            body,
            omit_content_length: false,
            chunk_size: None,
            chunk_delay: None,
            truncate_after: None,
        }
    }

    fn redirect(status: u16, location: impl Into<String>) -> Self {
        Self {
            status,
            reason: "Found",
            headers: vec![("Location", location.into())],
            body: Vec::new(),
            omit_content_length: false,
            chunk_size: None,
            chunk_delay: None,
            truncate_after: None,
        }
    }
}

async fn spawn_server<F>(handler: F) -> String
where
    F: Fn(usize, String) -> ServerResponse + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handler = Arc::new(handler);
    let counter = Arc::new(AtomicUsize::new(0));

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let h = handler.clone();
            let c = counter.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                let idx = c.fetch_add(1, Ordering::SeqCst);
                let resp = h(idx, req);

                let mut head = format!("HTTP/1.1 {} {}\r\n", resp.status, resp.reason);
                for (k, v) in &resp.headers {
                    head.push_str(&format!("{k}: {v}\r\n"));
                }
                if !resp.omit_content_length {
                    head.push_str(&format!("Content-Length: {}\r\n", resp.body.len()));
                }
                head.push_str("Connection: close\r\n\r\n");

                if socket.write_all(head.as_bytes()).await.is_err() {
                    return;
                }

                let limit = resp
                    .truncate_after
                    .unwrap_or(resp.body.len())
                    .min(resp.body.len());
                let slice = &resp.body[..limit];

                if let Some(cs) = resp.chunk_size {
                    for chunk in slice.chunks(cs.max(1)) {
                        if let Some(d) = resp.chunk_delay {
                            tokio::time::sleep(d).await;
                        }
                        if socket.write_all(chunk).await.is_err() {
                            return;
                        }
                        let _ = socket.flush().await;
                    }
                } else {
                    let _ = socket.write_all(slice).await;
                    let _ = socket.flush().await;
                }
            });
        }
    });

    format!("http://127.0.0.1:{}", addr.port())
}

// 1, 3, 19. Large 8 MiB streaming download with speed/ETA and never 100% before Verified.
#[tokio::test]
async fn streams_large_file_with_throttled_progress_and_verified_100_percent() {
    let dir = unique_temp_dir("large_stream");
    let size = 8 * 1024 * 1024;
    let body: Vec<u8> = (0..size).map(|i| ((i * 31) % 251) as u8).collect();
    let expected_sha = sha256_hex(&body);
    let body_clone = body.clone();

    let base = spawn_server(move |_idx, _req| {
        let mut r = ServerResponse::ok(body_clone.clone());
        r.chunk_size = Some(256 * 1024);
        r
    })
    .await;

    let engine = DownloadEngine::new(DownloadConfig {
        url_policy: UrlPolicy::allow_loopback_http_for_tests(),
        progress_emit_interval: Duration::from_millis(25),
        progress_min_byte_delta: 512 * 1024,
        ..DownloadConfig::default()
    })
    .unwrap();

    let req = DownloadRequest {
        url: format!("{base}/large.bin"),
        filename: "large.bin".to_owned(),
        destination_dir: dir.clone(),
        expected_size: Some(size as u64),
        expected_sha256: expected_sha.clone(),
        cleanup_on_cancel: true,
    };

    let events = Arc::new(std::sync::Mutex::new(Vec::<DownloadProgress>::new()));
    let events_clone = events.clone();
    let start = Instant::now();
    let result = engine
        .download(&req, CancellationToken::new(), move |p| {
            events_clone.lock().unwrap().push(p);
        })
        .await
        .unwrap();
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(15),
        "8 MiB loopback took {elapsed:?}"
    );

    assert_eq!(result.size, size as u64);
    assert_eq!(result.sha256, expected_sha);
    assert!(result.path.exists());
    assert!(!dir.join("large.bin.part.meta").exists());

    let collected = events.lock().unwrap().clone();
    assert!(collected.len() >= 3);
    assert!(
        collected.len() < 40,
        "expected throttled events, got {}",
        collected.len()
    );

    // Never report 100% before Verified.
    for snap in &collected {
        if snap.status != DownloadStatus::Verified {
            assert!(
                snap.percentage().is_some_and(|p| p < 100.0),
                "reported >=100% during status {:?}: {:?}",
                snap.status,
                snap.percentage()
            );
        }
    }
    let last = collected.last().unwrap();
    assert_eq!(last.status, DownloadStatus::Verified);
    assert_eq!(last.percentage(), Some(100.0));
    assert_eq!(last.eta_seconds, Some(0));

    let _ = std::fs::remove_dir_all(&dir);
}

// 2. Unknown content length (no Content-Length header and expected_size: None)
#[tokio::test]
async fn handles_unknown_content_length_until_verified() {
    let dir = unique_temp_dir("unknown_len");
    let body = b"streaming bytes without declared length".repeat(128);
    let expected_sha = sha256_hex(&body);
    let body_clone = body.clone();

    let base = spawn_server(move |_idx, _req| {
        let mut r = ServerResponse::ok(body_clone.clone());
        r.omit_content_length = true;
        r.chunk_size = Some(512);
        r
    })
    .await;

    let engine = DownloadEngine::new(DownloadConfig {
        url_policy: UrlPolicy::allow_loopback_http_for_tests(),
        ..DownloadConfig::default()
    })
    .unwrap();

    let req = DownloadRequest {
        url: format!("{base}/stream.bin"),
        filename: "stream.bin".to_owned(),
        destination_dir: dir.clone(),
        expected_size: None,
        expected_sha256: expected_sha.clone(),
        cleanup_on_cancel: true,
    };

    let events = Arc::new(std::sync::Mutex::new(Vec::<DownloadProgress>::new()));
    let events_clone = events.clone();
    let res = engine
        .download(&req, CancellationToken::new(), move |p| {
            events_clone.lock().unwrap().push(p);
        })
        .await
        .unwrap();

    assert_eq!(res.sha256, expected_sha);
    let collected = events.lock().unwrap().clone();
    assert!(
        collected
            .iter()
            .filter(|e| e.status == DownloadStatus::Downloading)
            .all(|e| e.total_bytes.is_none() && e.percentage().is_none())
    );
    assert_eq!(collected.last().unwrap().status, DownloadStatus::Verified);
    assert_eq!(collected.last().unwrap().percentage(), Some(100.0));

    let _ = std::fs::remove_dir_all(&dir);
}

// 4. Cancellation during retry backoff delay
#[tokio::test]
async fn cancels_cleanly_during_retry_delay() {
    let dir = unique_temp_dir("cancel_retry");
    let base = spawn_server(|_idx, _req| ServerResponse {
        status: 503,
        reason: "Service Unavailable",
        headers: vec![],
        body: Vec::new(),
        omit_content_length: false,
        chunk_size: None,
        chunk_delay: None,
        truncate_after: None,
    })
    .await;

    let engine = DownloadEngine::new(DownloadConfig {
        url_policy: UrlPolicy::allow_loopback_http_for_tests(),
        retry_policy: RetryPolicy {
            max_retries: 3,
            initial_delay: Duration::from_secs(5),
            max_delay: Duration::from_secs(10),
        },
        ..DownloadConfig::default()
    })
    .unwrap();

    let handle = engine
        .create_download(DownloadRequest {
            url: format!("{base}/retry.bin"),
            filename: "retry.bin".to_owned(),
            destination_dir: dir.clone(),
            expected_size: Some(100),
            expected_sha256: sha256_hex(b"x"),
            cleanup_on_cancel: true,
        })
        .await
        .unwrap();

    let id = handle.id().clone();
    let engine_arc = Arc::new(engine);
    let engine_clone = engine_arc.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(80)).await;
        engine_clone.cancel(&id).await;
    });

    let start = Instant::now();
    let err = engine_arc
        .start_download(&handle, |_| {})
        .await
        .unwrap_err();
    assert!(matches!(err, UpdaterError::Cancelled));
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!(
        engine_arc.status(handle.id()).await,
        Some(DownloadStatus::Cancelled)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// 5, 6, 22. Pause -> preserve partial even when cleanup_on_cancel=true -> restart recovery with new DownloadEngine
#[tokio::test]
async fn pause_and_restart_recovery_resume_with_new_engine() {
    let dir = unique_temp_dir("pause_recover");
    let body: Vec<u8> = (0..64 * 1024).map(|i| (i % 251) as u8).collect();
    let expected_sha = sha256_hex(&body);
    let body_clone = body.clone();
    let resumed_requests = Arc::new(AtomicUsize::new(0));
    let resumed_clone = resumed_requests.clone();

    let base = spawn_server(move |_idx, req| {
        if let Some(line) = req
            .lines()
            .find(|l| l.to_ascii_lowercase().starts_with("range: bytes="))
        {
            let offset_str = line.split('=').nth(1).unwrap().trim().trim_end_matches('-');
            let offset: usize = offset_str.parse().unwrap();
            resumed_clone.fetch_add(1, Ordering::SeqCst);
            ServerResponse {
                status: 206,
                reason: "Partial Content",
                headers: vec![
                    ("Content-Type", "application/octet-stream".to_owned()),
                    ("ETag", "\"etag-v2\"".to_owned()),
                    (
                        "Content-Range",
                        format!(
                            "bytes {offset}-{}/{}",
                            body_clone.len() - 1,
                            body_clone.len()
                        ),
                    ),
                ],
                body: body_clone[offset..].to_vec(),
                omit_content_length: false,
                chunk_size: Some(8192),
                chunk_delay: None,
                truncate_after: None,
            }
        } else {
            let mut r = ServerResponse::ok(body_clone.clone());
            r.headers.push(("ETag", "\"etag-v2\"".to_owned()));
            r.chunk_size = Some(4096);
            r.chunk_delay = Some(Duration::from_millis(25));
            r
        }
    })
    .await;

    let engine1 = Arc::new(
        DownloadEngine::new(DownloadConfig {
            url_policy: UrlPolicy::allow_loopback_http_for_tests(),
            ..DownloadConfig::default()
        })
        .unwrap(),
    );

    let req = DownloadRequest {
        url: format!("{base}/app.apk"),
        filename: "app.apk".to_owned(),
        destination_dir: dir.clone(),
        expected_size: Some(body.len() as u64),
        expected_sha256: expected_sha.clone(),
        cleanup_on_cancel: true, // Pause MUST still preserve partial file!
    };

    let handle = engine1.create_download(req.clone()).await.unwrap();
    let id = handle.id().clone();
    let e1_clone = engine1.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert!(e1_clone.pause(&id).await);
    });

    let err = engine1.start_download(&handle, |_| {}).await.unwrap_err();
    assert!(matches!(err, UpdaterError::Paused));
    assert_eq!(
        engine1.status(handle.id()).await,
        Some(DownloadStatus::Paused)
    );
    assert!(!dir.join("app.apk").exists());

    // Simulate process restart with a brand new DownloadEngine instance.
    let recoverable = discover_recoverable_downloads(&dir).await.unwrap();
    assert_eq!(recoverable.len(), 1);
    assert_eq!(recoverable[0].metadata.status, DownloadStatus::Paused);
    assert!(recoverable[0].bytes_on_disk > 0);
    assert!(recoverable[0].bytes_on_disk < body.len() as u64);

    let engine2 = DownloadEngine::new(DownloadConfig {
        url_policy: UrlPolicy::allow_loopback_http_for_tests(),
        ..DownloadConfig::default()
    })
    .unwrap();
    let discovered = engine2.recover_interrupted(&dir).await.unwrap();
    assert_eq!(discovered.len(), 1);

    let done = engine2.resume(&req, |_| {}).await.unwrap();
    assert!(done.resumed);
    assert_eq!(done.sha256, expected_sha);
    assert_eq!(resumed_requests.load(Ordering::SeqCst), 1);
    assert_eq!(
        engine2.completed_path(&done.download_id).await,
        Some(dir.join("app.apk"))
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// 7 & 8. Server ignoring Range (200 OK) restarts cleanly; invalid Content-Range rejected.
#[tokio::test]
async fn server_ignoring_range_restarts_cleanly_and_bad_content_range_is_rejected() {
    let dir = unique_temp_dir("range_edge");
    let body: Vec<u8> = (0..10_000).map(|i| (i % 199) as u8).collect();
    let expected_sha = sha256_hex(&body);
    let body_clone = body.clone();

    // Attempt 0: truncate after 3000 bytes with ETag.
    // Attempt 1: ignore Range header and send full 200 OK -> must restart cleanly and match hash!
    let ignore_base = spawn_server(move |idx, _req| {
        let mut r = ServerResponse::ok(body_clone.clone());
        r.headers.push(("ETag", "\"same\"".to_owned()));
        if idx == 0 {
            r.truncate_after = Some(3000);
        }
        r
    })
    .await;

    let engine = DownloadEngine::new(DownloadConfig {
        url_policy: UrlPolicy::allow_loopback_http_for_tests(),
        retry_policy: RetryPolicy {
            max_retries: 2,
            initial_delay: Duration::from_millis(5),
            max_delay: Duration::from_millis(10),
        },
        ..DownloadConfig::default()
    })
    .unwrap();

    let req = DownloadRequest {
        url: format!("{ignore_base}/ignored.bin"),
        filename: "ignored.bin".to_owned(),
        destination_dir: dir.clone(),
        expected_size: Some(body.len() as u64),
        expected_sha256: expected_sha.clone(),
        cleanup_on_cancel: true,
    };
    let res = engine
        .download(&req, CancellationToken::new(), |_| {})
        .await
        .unwrap();
    assert!(!res.resumed);
    assert_eq!(res.sha256, expected_sha);

    // Invalid Content-Range (start offset mismatch).
    let body_clone2 = body.clone();
    let bad_range_base = spawn_server(move |idx, _req| {
        if idx == 0 {
            let mut r = ServerResponse::ok(body_clone2.clone());
            r.headers.push(("ETag", "\"e1\"".to_owned()));
            r.truncate_after = Some(3000);
            r
        } else {
            ServerResponse {
                status: 206,
                reason: "Partial Content",
                headers: vec![
                    ("Content-Type", "application/octet-stream".to_owned()),
                    ("ETag", "\"e1\"".to_owned()),
                    (
                        "Content-Range",
                        format!("bytes 100-9999/{}", body_clone2.len()),
                    ),
                ],
                body: body_clone2[100..].to_vec(),
                omit_content_length: false,
                chunk_size: None,
                chunk_delay: None,
                truncate_after: None,
            }
        }
    })
    .await;

    let bad_engine = DownloadEngine::new(DownloadConfig {
        url_policy: UrlPolicy::allow_loopback_http_for_tests(),
        retry_policy: RetryPolicy {
            max_retries: 1,
            initial_delay: Duration::from_millis(5),
            max_delay: Duration::from_millis(10),
        },
        ..DownloadConfig::default()
    })
    .unwrap();
    let bad_req = DownloadRequest {
        url: format!("{bad_range_base}/badrange.bin"),
        filename: "badrange.bin".to_owned(),
        destination_dir: dir.clone(),
        expected_size: Some(body.len() as u64),
        expected_sha256: expected_sha,
        cleanup_on_cancel: true,
    };
    let err = bad_engine
        .download(&bad_req, CancellationToken::new(), |_| {})
        .await
        .unwrap_err();
    assert!(matches!(err, UpdaterError::Network(_)));
    assert!(!dir.join("badrange.bin").exists());

    let _ = std::fs::remove_dir_all(&dir);
}

// 10 & 11. Retry limits & exponential backoff math.
#[tokio::test]
async fn enforces_retry_limit_and_exponential_backoff() {
    let policy = RetryPolicy {
        max_retries: 3,
        initial_delay: Duration::from_millis(50),
        max_delay: Duration::from_millis(180),
    };
    assert_eq!(policy.delay_for_attempt(0, None), Duration::from_millis(50));
    assert_eq!(
        policy.delay_for_attempt(1, None),
        Duration::from_millis(100)
    );
    assert_eq!(
        policy.delay_for_attempt(2, None),
        Duration::from_millis(180)
    );
    assert_eq!(
        policy.delay_for_attempt(0, Some(Duration::from_secs(10))),
        Duration::from_millis(180)
    );

    let dir = unique_temp_dir("retry_limit");
    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_clone = attempts.clone();
    let base = spawn_server(move |_idx, _req| {
        attempts_clone.fetch_add(1, Ordering::SeqCst);
        ServerResponse {
            status: 500,
            reason: "Internal Server Error",
            headers: vec![],
            body: Vec::new(),
            omit_content_length: false,
            chunk_size: None,
            chunk_delay: None,
            truncate_after: None,
        }
    })
    .await;

    let engine = DownloadEngine::new(DownloadConfig {
        url_policy: UrlPolicy::allow_loopback_http_for_tests(),
        retry_policy: RetryPolicy {
            max_retries: 2,
            initial_delay: Duration::from_millis(10),
            max_delay: Duration::from_millis(40),
        },
        ..DownloadConfig::default()
    })
    .unwrap();

    let err = engine
        .download(
            &DownloadRequest {
                url: format!("{base}/fail.bin"),
                filename: "fail.bin".to_owned(),
                destination_dir: dir.clone(),
                expected_size: Some(10),
                expected_sha256: sha256_hex(b"0123456789"),
                cleanup_on_cancel: true,
            },
            CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap_err();

    assert!(matches!(err, UpdaterError::ServerError { status: 500, .. }));
    assert_eq!(attempts.load(Ordering::SeqCst), 3); // 1 initial + 2 retries

    let _ = std::fs::remove_dir_all(&dir);
}

// 12. Invalid redirects (excessive hops, unsupported scheme, embedded credentials)
#[tokio::test]
async fn rejects_invalid_and_excessive_redirects() {
    let dir = unique_temp_dir("redirects");

    // Build a self-redirecting server.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let self_port = listener.local_addr().unwrap().port();
    let self_url = format!("http://127.0.0.1:{self_port}/loop");
    let self_url_clone = self_url.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let target = self_url_clone.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                let _ = socket.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = socket.write_all(resp.as_bytes()).await;
            });
        }
    });

    let engine = DownloadEngine::new(DownloadConfig {
        url_policy: UrlPolicy::allow_loopback_http_for_tests().with_max_redirects(2),
        ..DownloadConfig::default()
    })
    .unwrap();

    let err = engine
        .download(
            &DownloadRequest {
                url: self_url,
                filename: "redir.bin".to_owned(),
                destination_dir: dir.clone(),
                expected_size: Some(4),
                expected_sha256: sha256_hex(b"test"),
                cleanup_on_cancel: true,
            },
            CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap_err();
    assert!(matches!(err, UpdaterError::InvalidRedirect(_)));

    // Redirect to ftp:// scheme rejected.
    let ftp_base =
        spawn_server(|_idx, _req| ServerResponse::redirect(302, "ftp://example.com/file.bin"))
            .await;
    let err = engine
        .download(
            &DownloadRequest {
                url: format!("{ftp_base}/a"),
                filename: "ftp.bin".to_owned(),
                destination_dir: dir.clone(),
                expected_size: Some(4),
                expected_sha256: sha256_hex(b"test"),
                cleanup_on_cancel: true,
            },
            CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap_err();
    assert!(matches!(err, UpdaterError::InvalidRedirect(_)));

    // Redirect containing embedded user:pass@ credentials rejected.
    let cred_base = spawn_server(|_idx, _req| {
        ServerResponse::redirect(302, "http://user:pass@127.0.0.1/file.bin")
    })
    .await;
    let err = engine
        .download(
            &DownloadRequest {
                url: format!("{cred_base}/a"),
                filename: "cred.bin".to_owned(),
                destination_dir: dir.clone(),
                expected_size: Some(4),
                expected_sha256: sha256_hex(b"test"),
                cleanup_on_cancel: true,
            },
            CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap_err();
    assert!(matches!(err, UpdaterError::InvalidRedirect(_)));

    let _ = std::fs::remove_dir_all(&dir);
}

// 13, 14, 15. Strict HTTPS-only, path traversal, and unsafe filenames rejected at create_download
#[tokio::test]
async fn create_download_rejects_http_and_unsafe_filenames() {
    let dir = unique_temp_dir("strict_validate");
    let engine = DownloadEngine::new(DownloadConfig::default()).unwrap();
    let hash = sha256_hex(b"payload");

    let err = engine
        .create_download(DownloadRequest {
            url: "http://example.com/app.apk".to_owned(),
            filename: "app.apk".to_owned(),
            destination_dir: dir.clone(),
            expected_size: Some(7),
            expected_sha256: hash.clone(),
            cleanup_on_cancel: true,
        })
        .await
        .unwrap_err();
    assert!(matches!(err, UpdaterError::InvalidUrl(_)));

    for bad_name in ["../escape.apk", "sub/app.apk", "CON.apk", "bad\0name", ""] {
        let err = engine
            .create_download(DownloadRequest {
                url: "https://example.com/app.apk".to_owned(),
                filename: bad_name.to_owned(),
                destination_dir: dir.clone(),
                expected_size: Some(7),
                expected_sha256: hash.clone(),
                cleanup_on_cancel: true,
            })
            .await
            .unwrap_err();
        assert!(
            matches!(err, UpdaterError::UnsafeFilename(_)),
            "expected UnsafeFilename for '{bad_name}', got {err:?}"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

// 17. Existing-file conflicts: Error, Overwrite, RenameUnique
#[tokio::test]
async fn respects_existing_file_conflict_policies() {
    let dir = unique_temp_dir("conflicts");
    let body = b"new-verified-content".to_vec();
    let expected_sha = sha256_hex(&body);
    let body_clone = body.clone();
    let base = spawn_server(move |_idx, _req| ServerResponse::ok(body_clone.clone())).await;

    std::fs::write(dir.join("app.apk"), b"existing-older-file").unwrap();

    let req = DownloadRequest {
        url: format!("{base}/app.apk"),
        filename: "app.apk".to_owned(),
        destination_dir: dir.clone(),
        expected_size: Some(body.len() as u64),
        expected_sha256: expected_sha.clone(),
        cleanup_on_cancel: true,
    };

    // Error policy refuses to touch existing file.
    let err_engine = DownloadEngine::new(DownloadConfig {
        url_policy: UrlPolicy::allow_loopback_http_for_tests(),
        existing_file_policy: ExistingFilePolicy::Error,
        ..DownloadConfig::default()
    })
    .unwrap();
    assert!(
        err_engine
            .download(&req, CancellationToken::new(), |_| {})
            .await
            .is_err()
    );
    assert_eq!(
        std::fs::read(dir.join("app.apk")).unwrap(),
        b"existing-older-file"
    );

    // RenameUnique keeps existing file and writes sibling app-1.apk.
    let unique_engine = DownloadEngine::new(DownloadConfig {
        url_policy: UrlPolicy::allow_loopback_http_for_tests(),
        existing_file_policy: ExistingFilePolicy::RenameUnique,
        ..DownloadConfig::default()
    })
    .unwrap();
    let res = unique_engine
        .download(&req, CancellationToken::new(), |_| {})
        .await
        .unwrap();
    assert_eq!(res.path, dir.join("app-1.apk"));
    assert_eq!(std::fs::read(&res.path).unwrap(), body);
    assert_eq!(
        std::fs::read(dir.join("app.apk")).unwrap(),
        b"existing-older-file"
    );

    // Overwrite replaces existing file atomically.
    let overwrite_engine = DownloadEngine::new(DownloadConfig {
        url_policy: UrlPolicy::allow_loopback_http_for_tests(),
        existing_file_policy: ExistingFilePolicy::Overwrite,
        ..DownloadConfig::default()
    })
    .unwrap();
    let res = overwrite_engine
        .download(&req, CancellationToken::new(), |_| {})
        .await
        .unwrap();
    assert_eq!(res.path, dir.join("app.apk"));
    assert_eq!(std::fs::read(dir.join("app.apk")).unwrap(), body);

    let _ = std::fs::remove_dir_all(&dir);
}

// 16, 20, 21. Incomplete download & quarantine policy on corrupted artifact
#[tokio::test]
async fn quarantines_corrupted_file_and_rejects_incomplete_stream() {
    let dir = unique_temp_dir("quarantine");
    let expected = b"expected-authentic-data-123456".to_vec();
    let expected_sha = sha256_hex(&expected);

    let corrupt_base =
        spawn_server(|_idx, _req| ServerResponse::ok(b"TAMPERED-authentic-data-123456".to_vec()))
            .await;

    let engine = DownloadEngine::new(DownloadConfig {
        url_policy: UrlPolicy::allow_loopback_http_for_tests(),
        integrity_failure_policy: IntegrityFailurePolicy::Quarantine,
        retry_policy: RetryPolicy {
            max_retries: 1,
            initial_delay: Duration::from_millis(5),
            max_delay: Duration::from_millis(10),
        },
        ..DownloadConfig::default()
    })
    .unwrap();

    let err = engine
        .download(
            &DownloadRequest {
                url: format!("{corrupt_base}/bad.apk"),
                filename: "bad.apk".to_owned(),
                destination_dir: dir.clone(),
                expected_size: Some(expected.len() as u64),
                expected_sha256: expected_sha.clone(),
                cleanup_on_cancel: true,
            },
            CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap_err();
    assert!(matches!(err, UpdaterError::ChecksumMismatch { .. }));
    assert!(!dir.join("bad.apk").exists());
    let q_entries: Vec<_> = std::fs::read_dir(dir.join(".quarantine"))
        .unwrap()
        .collect();
    assert_eq!(q_entries.len(), 1);

    // Incomplete truncated stream fails ContentLengthMismatch when retries exhausted.
    let exp_clone = expected.clone();
    let trunc_base = spawn_server(move |_idx, _req| {
        let mut r = ServerResponse::ok(exp_clone.clone());
        r.omit_content_length = true;
        r.truncate_after = Some(10);
        r
    })
    .await;
    let err = engine
        .download(
            &DownloadRequest {
                url: format!("{trunc_base}/trunc.apk"),
                filename: "trunc.apk".to_owned(),
                destination_dir: dir.clone(),
                expected_size: Some(expected.len() as u64),
                expected_sha256: expected_sha,
                cleanup_on_cancel: true,
            },
            CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap_err();
    assert!(matches!(err, UpdaterError::ContentLengthMismatch { .. }));
    assert!(!dir.join("trunc.apk").exists());

    let _ = std::fs::remove_dir_all(&dir);
}

// 18. Concurrency limit enforcement
#[tokio::test]
async fn limits_concurrent_downloads() {
    let dir = unique_temp_dir("concurrency");
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let body = vec![7u8; 4096];
    let expected_sha = sha256_hex(&body);

    let base = {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let active_c = active.clone();
        let peak_c = peak.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let body = body.clone();
                let active_c = active_c.clone();
                let peak_c = peak_c.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 1024];
                    let _ = socket.read(&mut buf).await;
                    let cur = active_c.fetch_add(1, Ordering::SeqCst) + 1;
                    peak_c.fetch_max(cur, Ordering::SeqCst);
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(head.as_bytes()).await;
                    for chunk in body.chunks(1024) {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                        let _ = socket.write_all(chunk).await;
                        let _ = socket.flush().await;
                    }
                    active_c.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        format!("http://127.0.0.1:{}", addr.port())
    };

    let engine = Arc::new(
        DownloadEngine::new(DownloadConfig {
            url_policy: UrlPolicy::allow_loopback_http_for_tests(),
            max_concurrent_downloads: 1,
            ..DownloadConfig::default()
        })
        .unwrap(),
    );

    let e1 = engine.clone();
    let e2 = engine.clone();
    let req1 = DownloadRequest {
        url: format!("{base}/f1.bin"),
        filename: "f1.bin".to_owned(),
        destination_dir: dir.clone(),
        expected_size: Some(4096),
        expected_sha256: expected_sha.clone(),
        cleanup_on_cancel: true,
    };
    let req2 = DownloadRequest {
        url: format!("{base}/f2.bin"),
        filename: "f2.bin".to_owned(),
        destination_dir: dir.clone(),
        expected_size: Some(4096),
        expected_sha256: expected_sha,
        cleanup_on_cancel: true,
    };

    let (r1, r2) = tokio::join!(
        e1.download(&req1, CancellationToken::new(), |_| {}),
        e2.download(&req2, CancellationToken::new(), |_| {})
    );
    assert!(r1.is_ok());
    assert!(r2.is_ok());
    assert_eq!(peak.load(Ordering::SeqCst), 1);

    let _ = std::fs::remove_dir_all(&dir);
}

// 18b. Insufficient storage accounts for existing partial bytes.
struct StaticSpaceChecker(u64);
impl StorageSpaceChecker for StaticSpaceChecker {
    fn available_bytes(&self, _dir: &std::path::Path) -> universal_updater_core::Result<u64> {
        Ok(self.0)
    }
}

#[tokio::test]
async fn storage_checker_blocks_insufficient_disk_space() {
    let dir = unique_temp_dir("space");
    let engine = DownloadEngine::new(DownloadConfig {
        url_policy: UrlPolicy::allow_loopback_http_for_tests(),
        ..DownloadConfig::default()
    })
    .unwrap()
    .with_storage_checker(Arc::new(StaticSpaceChecker(200)));

    let err = engine
        .download(
            &DownloadRequest {
                url: "http://127.0.0.1:9/a.apk".to_owned(),
                filename: "a.apk".to_owned(),
                destination_dir: dir.clone(),
                expected_size: Some(1024),
                expected_sha256: sha256_hex(b"abc"),
                cleanup_on_cancel: true,
            },
            CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        UpdaterError::InsufficientStorage {
            required: 1024,
            available: 200
        }
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

// 23 & 24. Phase 2 state machine transitions (valid & invalid)
#[test]
fn download_state_transitions_match_phase2_contract() {
    let mut sm = UpdateStateMachine::new();
    sm.transition(UpdateState::Checking).unwrap();
    sm.transition(UpdateState::UpdateAvailable).unwrap();
    sm.transition(UpdateState::Downloading).unwrap();
    sm.transition(UpdateState::DownloadPaused).unwrap();
    sm.transition(UpdateState::Downloading).unwrap();
    sm.transition(UpdateState::Verifying).unwrap();
    sm.transition(UpdateState::Verified).unwrap();

    // Invalid direct transitions.
    let mut bad = UpdateStateMachine::new();
    assert!(bad.transition(UpdateState::Verified).is_err());
    bad.transition(UpdateState::Checking).unwrap();
    bad.transition(UpdateState::UpdateAvailable).unwrap();
    bad.transition(UpdateState::Downloading).unwrap();
    bad.transition(UpdateState::DownloadPaused).unwrap();
    assert!(bad.transition(UpdateState::Verified).is_err());
    assert!(bad.transition(UpdateState::Verifying).is_err());
}
