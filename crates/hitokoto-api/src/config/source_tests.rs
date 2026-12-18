use std::fs;

use super::ConfigError;

#[test]
fn overrides_replace_arrays_and_do_not_search_parent_directories() {
    let dir = tempfile::tempdir().expect("test directory");
    let root = dir.path();
    let sub = root.join("etc");
    fs::create_dir(&sub).expect("config directory");
    let file = sub.join("custom.yaml");
    fs::write(
        &file,
        "server:\n  port: 8010\n  hosts: ['file']\nsentences:\n  local_dir: local\n",
    )
    .expect("YAML");
    fs::write(root.join(".env"), "server.port=8999\n").expect("parent dotenv");
    let base = super::resolve(root, Some(&file), [], []).expect("YAML alone");
    assert_eq!(base.server.port, 8010);
    fs::write(
        sub.join(".env"),
        "server.port=8011\nserver.hosts='[\"::1\",\"127.0.0.1\"]'\nserver.compress_body=false\n",
    )
    .expect("dotenv");
    let from_env = super::resolve(root, Some(&file), [], []).expect("with sibling");
    assert_eq!(from_env.server.port, 8011);
    assert_eq!(
        from_env.server.addresses().expect("list"),
        ["::1", "127.0.0.1"]
    );
    assert!(!from_env.server.compress_body);
    let cli = [("server.port".to_string(), "8012".to_string())];
    let from_cli = super::resolve(
        root,
        Some(&file),
        cli.clone(),
        [("server.port".into(), "undefined".into())],
    )
    .expect("CLI");
    assert_eq!(from_cli.server.port, 8012);
    let merged = super::resolve(
        root,
        Some(&file),
        cli,
        [
            ("SERVER.PORT".into(), "8013".into()),
            ("server.hosts".into(), "[]".into()),
        ],
    )
    .expect("process");
    assert_eq!(merged.server.port, 8013);
    assert_eq!(merged.server.addresses().expect("empty list"), ["0.0.0.0"]);
}

#[test]
fn preserves_original_and_never_overwrites_yaml() {
    let dir = tempfile::tempdir().expect("test directory");
    let root = dir.path();
    let old = root.join("config.json");
    let file = root.join("etc/other.yml");
    let bytes = br#"{"sentences":{"local_dir":"local"},"server":{"port":8010}}"#;
    fs::write(&old, bytes).expect("legacy");
    let config = super::resolve(root, Some(&file), [], []).expect("migration");
    assert_eq!(config.server.port, 8010);
    assert_eq!(fs::read(&old).expect("preserved"), bytes);
    fs::write(&file, "sentences: {local_dir: other}\nserver: {port: 8011}").expect("replacement");
    assert_eq!(
        super::resolve(root, Some(&file), [], [])
            .expect("both files")
            .server
            .port,
        8011
    );
    assert!(super::migrate(&old, &file).is_err());
    assert_eq!(
        super::resolve(root, Some(&file), [], [])
            .expect("unchanged")
            .server
            .port,
        8011
    );
}

#[test]
fn malformed_legacy_input_leaves_no_yaml_or_exposed_values() {
    let dir = tempfile::tempdir().expect("test directory");
    fs::write(dir.path().join("config.json"), "{invalid-marker").expect("malformed input");
    let error = super::resolve(dir.path(), None, [], [])
        .err()
        .expect("invalid JSON");
    assert!(matches!(error, ConfigError::Legacy { .. }));
    assert!(!error.to_string().contains("invalid-marker"));
    assert!(!dir.path().join("config.yml").exists());
}

#[test]
fn v2_example_accepts_dotted_cli_arguments() {
    let dir = tempfile::tempdir().expect("test directory");
    fs::write(
        dir.path().join("config.yml"),
        include_str!("../../../../apps/api/config.example.yml"),
    )
    .expect("example");
    let args = super::command()
        .try_get_matches_from([
            "hitokoto-api",
            "-D",
            "--sentences.local_dir=fixtures",
            "--server.port",
            "8051",
        ])
        .expect("CLI");
    let cli = super::KEYS.iter().filter_map(|&key| {
        args.try_get_one::<String>(key)
            .ok()
            .flatten()
            .map(|v| (key.to_owned(), v.clone()))
    });
    let config = super::resolve(dir.path(), None, cli, []).expect("v2 example");
    assert!(config.dev);
    assert_eq!(config.server.port, 8051);
}

#[test]
fn process_can_set_port_without_any_yaml() {
    let dir = tempfile::tempdir().expect("test directory");
    let config = super::resolve(
        dir.path(),
        None,
        [],
        [
            ("server.port".into(), "8008".into()),
            ("server.accept".into(), "primary".into()),
            ("workers".into(), "2".into()),
            ("DEV".into(), "1".into()),
            ("sentences.local_dir".into(), "fixture".into()),
            ("sentences.integrity".into(), "auto".into()),
            ("sentences.reload_jitter_ms".into(), "0".into()),
        ],
    )
    .expect("process");
    assert!(config.dev);
    assert_eq!(config.server.port, 8008);
}

#[test]
fn statistics_and_telemetry_defaults_and_overrides() {
    let dir = tempfile::tempdir().unwrap();
    let defaults = super::resolve(dir.path(), None, [], []).unwrap();
    assert!(!defaults.dev && defaults.redis.host.is_empty());
    let flags = defaults.telemetry;
    assert!(!flags.error && !flags.performance && !flags.debug);
    assert_eq!(defaults.requests.save_interval_ms, 10_000);
    let config = super::resolve(
        dir.path(),
        None,
        [],
        [
            ("requests.hosts".into(), r#"["a","a","b"]"#.into()),
            ("requests.save_interval_ms".into(), "200".into()),
            ("telemetry.error".into(), "true".into()),
        ],
    )
    .unwrap();
    assert!(config.telemetry.error && !config.telemetry.performance);
    assert_eq!(config.requests.hosts, ["a", "b"]);
    assert_eq!(config.requests.save_interval_ms, 200);
    for (key, value) in [
        ("requests.save_interval_ms", "0"),
        ("requests.hosts", r#"[""]"#),
        ("redis.database", "-1"),
    ] {
        assert!(matches!(
            super::resolve(dir.path(), None, [], [(key.into(), value.into())]),
            Err(ConfigError::InvalidStatistics)
        ));
    }
}
