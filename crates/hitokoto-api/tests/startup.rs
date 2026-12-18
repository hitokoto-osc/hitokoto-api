//! Fatal diagnostics must survive immediate process exit without echoing input.
use std::fs;
use std::process::Command;

#[test]
fn failure_flushes_one_safe_json_record_per_sink() {
    let dir = tempfile::tempdir().expect("test directory");
    let output = Command::new(env!("CARGO_BIN_EXE_hitokoto-api"))
        .env_clear()
        .env("HITOKOTO_DATA_DIR", dir.path())
        .env("RUST_LOG", "off")
        .env("json_logging", "true")
        .env("sentences.startup_retries", "1")
        .env("sentences.local_dir", dir.path().join("private-marker"))
        .output()
        .expect("run application");
    assert_eq!(output.status.code(), Some(1));
    let file = fs::read(dir.path().join("logs/hitokoto_error.log")).expect("error log");
    for bytes in [file, output.stderr] {
        let line = String::from_utf8(bytes).expect("UTF-8");
        assert!(!line.contains("private-marker"));
        let entry: serde_json::Value = serde_json::from_str(&line).expect("one JSON log entry");
        assert_eq!(entry["level"], "ERROR");
        assert_eq!(entry["fields"]["code"], "bundle");
    }
}
