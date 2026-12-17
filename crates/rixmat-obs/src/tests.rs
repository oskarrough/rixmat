use super::*;
use std::process::Command;
use tempfile::tempdir;

#[test]
fn structured_only() {
    let dir = tempdir().unwrap();
    let logger = Logger::new(dir.path(), "test", 4096).unwrap();
    tracing::subscriber::with_default(tracing_subscriber::registry().with(logger), || {
        tracing::info!(
            cat = "sync",
            op = "open_room",
            ms = 14.2,
            msg = "room\nopened",
            token = "SECRET",
            body = "SECRET",
            error = "Bearer SECRET",
            "SECRET"
        );
        tracing::error!(target:"matrix_sdk",msg="SECRET");
    });
    let text = fs::read_to_string(dir.path().join("logs/events.jsonl")).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(!text.contains("SECRET"));
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["ms"], 14.2);
    assert_eq!(v["msg"], "room\nopened");
    assert_eq!(v["lvl"], "INFO");
    assert_eq!(v["error"], "[redacted]");
    for secret in ["access_token=123", "recovery key: abc", "a message body"] {
        assert_eq!(redact_error(secret), "[redacted]");
    }
}

#[test]
fn rotates_whole_lines() {
    let dir = tempdir().unwrap();
    let logger = Logger::new(dir.path(), "test", 120).unwrap();
    for i in 0..5 {
        logger.write(json!({"index":i})).unwrap();
    }
    let logs = dir.path().join("logs");
    assert_eq!(logs.read_dir().unwrap().count(), 3);
    for (suffix, i) in [("", 4), (".1", 3), (".2", 2)] {
        let v: Value =
            serde_json::from_reader(File::open(logs.join(format!("events.jsonl{suffix}"))).unwrap()).unwrap();
        assert_eq!(v["index"], i);
    }
}

#[test]
fn nearest_rank_over_recent_samples() {
    let mut t = PerfTracker::default();
    t.frame(1000.0);
    for i in 1..=256 {
        t.frame(i as f64);
    }
    t.frame(f64::NAN);
    t.operation("sync", 8.0);
    let s = t.snapshot();
    assert_eq!(s.frames.count, 256);
    assert_eq!(s.frames.p50_ms, 128.0);
    assert_eq!(s.frames.p95_ms, 244.0);
    assert_eq!(s.frames.max_ms, 256.0);
    assert_eq!(s.operations["sync"].p95_ms, 8.0);
}

#[test]
fn crash_and_queries() {
    if let Some(dir) = std::env::var_os("RIXMAT_TEST_CRASH_DIR") {
        assert!(snapshot().is_none());
        let logger = init(&dir, "test").unwrap();
        install_panic_hook(dir, "test").unwrap();
        record("frame", std::time::Duration::from_millis(50), false);
        record("sync", std::time::Duration::from_millis(10), true);
        record("room_switch", std::time::Duration::from_millis(85), false);
        let perf = snapshot().unwrap();
        assert_eq!(perf.operations["sync"].count, 1);
        logger.summary(&perf).unwrap();
        panic!("test failure");
    }
    let dir = tempdir().unwrap();
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::crash_and_queries", "--nocapture"])
        .env("RIXMAT_TEST_CRASH_DIR", dir.path())
        .output()
        .unwrap();
    assert!(!child.status.success());
    assert!(String::from_utf8_lossy(&child.stderr).contains("test failure"));
    let query = |args: &[&str]| -> Value {
        let result = Command::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/logs.sh"))
            .args(args)
            .env("RIXMAT_OBS_DIR", dir.path())
            .output()
            .unwrap();
        assert!(result.status.success());
        serde_json::from_slice(result.stdout.split(|b| *b == b'\n').next().unwrap()).unwrap()
    };
    assert_eq!(query(&["errors"])["ms"], 10.0);
    assert_eq!(query(&["slow", "20"])["op"], "room_switch");
    assert_eq!(query(&["summary"])["op"], "frame");
    let crash = query(&["crashes"]);
    assert_eq!(crash["msg"], "test failure");
    for key in ["backtrace", "location", "thread", "ts", "app_version"] {
        assert!(crash[key].is_string());
    }
}
