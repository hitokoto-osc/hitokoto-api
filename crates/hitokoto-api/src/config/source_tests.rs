use std::fs;

use super::ConfigError;

#[test]
fn editor_schema_references_do_not_change_runtime_settings() {
    let dir = tempfile::tempdir().unwrap();
    let example = include_str!("../../config.example.yml");
    let file = dir.path().join("config.yml");
    for yaml in [
        example.to_owned(),
        format!("$schema: ./config.schema.json\n{example}"),
    ] {
        // Only the editor reads the schema. The service needs no schema file.
        fs::write(&file, yaml).unwrap();
        let config = super::resolve(dir.path(), None, false, []).unwrap();
        assert_eq!(config.server.addresses().unwrap(), ["127.0.0.1"]);
        assert_eq!(config.server.port, 8000);
        assert_eq!(config.requests.save_interval_ms, 10_000);
        assert!(config.requests.hosts.is_empty());
        assert_eq!(
            config.sentences.local_dir,
            std::path::Path::new("tests/fixtures/bundle/v1.0.1")
        );
    }
}

#[test]
fn optional_integer_distinguishes_null_from_an_invalid_override() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("config.yml");
    for (value, expected) in [("null", None), ("0", Some(0)), ("100", Some(100))] {
        fs::write(&file, format!("sentences: {{reload_jitter_ms: {value}}}")).unwrap();
        let config = super::resolve(dir.path(), None, false, []).unwrap();
        assert_eq!(config.sentences.reload_jitter_ms, expected);
    }
    let load = |value: &str| {
        super::resolve(
            dir.path(),
            None,
            false,
            [("HITOKOTO_SENTENCES__RELOAD_JITTER_MS".into(), value.into())],
        )
    };
    assert_eq!(
        load(&u64::MAX.to_string())
            .unwrap()
            .sentences
            .reload_jitter_ms,
        Some(u64::MAX)
    );
    for invalid in ["", "-1", "1.0", "18446744073709551616"] {
        assert!(load(invalid).is_err());
    }
}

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
    fs::write(root.join(".env"), "HITOKOTO_SERVER__PORT=8999\n").expect("parent dotenv");
    let base = super::resolve(root, Some(&file), false, []).expect("YAML alone");
    assert_eq!(base.server.port, 8010);
    fs::write(
        sub.join(".env"),
        "HITOKOTO_SERVER__PORT=8011\nHITOKOTO_SERVER__HOSTS='[\"::1\",\"127.0.0.1\"]'\nHITOKOTO_SERVER__COMPRESS_BODY=false\nHITOKOTO_DEV=false\n",
    )
    .expect("dotenv");
    let from_env = super::resolve(root, Some(&file), false, []).expect("with sibling");
    assert_eq!(from_env.server.port, 8011);
    assert_eq!(
        from_env.server.addresses().expect("list"),
        ["::1", "127.0.0.1"]
    );
    assert!(!from_env.server.compress_body);
    let from_cli = super::resolve(root, Some(&file), true, []).unwrap();
    assert!(from_cli.dev);
    let merged = super::resolve(
        root,
        Some(&file),
        true,
        [
            ("HITOKOTO_SERVER__PORT".into(), "8013".into()),
            ("HITOKOTO_SERVER__HOSTS".into(), "[]".into()),
            ("HITOKOTO_DEV".into(), "false".into()),
        ],
    )
    .unwrap();
    assert!(!merged.dev);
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
    let config = super::resolve(root, Some(&file), false, []).expect("migration");
    assert_eq!(config.server.port, 8010);
    assert_eq!(fs::read(&old).expect("preserved"), bytes);
    fs::write(&file, "sentences: {local_dir: other}\nserver: {port: 8011}").expect("replacement");
    assert_eq!(
        super::resolve(root, Some(&file), false, [])
            .expect("both files")
            .server
            .port,
        8011
    );
    assert!(super::migrate(&old, &file).is_err());
    assert_eq!(
        super::resolve(root, Some(&file), false, [])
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
    let error = super::resolve(dir.path(), None, false, [])
        .err()
        .expect("invalid JSON");
    assert!(matches!(error, ConfigError::Legacy { .. }));
    assert!(!error.to_string().contains("invalid-marker"));
    assert!(!dir.path().join("config.yml").exists());
}

#[test]
fn v2_yaml_works_with_a_fixed_cli_surface() {
    let dir = tempfile::tempdir().expect("test directory");
    fs::write(
        dir.path().join("config.yml"),
        include_str!("../../../../tests/fixtures/v2-config.yml"),
    )
    .expect("example");
    let args = super::command()
        .try_get_matches_from(["hitokoto-api", "-D", "-c", "custom.yml"])
        .unwrap();
    assert_eq!(
        args.get_one::<std::path::PathBuf>("config_file").unwrap(),
        std::path::Path::new("custom.yml")
    );
    let config = super::resolve(dir.path(), None, args.get_flag("dev"), []).expect("v2 example");
    assert!(config.dev);
    for arg in [
        "--sentences.local_dir=fixtures",
        "--server.port=8051",
        "--workers=2",
        "--dev=false",
    ] {
        assert!(
            super::command()
                .try_get_matches_from(["hitokoto-api", arg])
                .is_err()
        );
    }
    for arg in ["--export-requests", "--import-requests", "--dev"] {
        assert!(
            super::command()
                .try_get_matches_from(["hitokoto-api", arg])
                .is_ok()
        );
    }
    assert!(
        super::command()
            .try_get_matches_from(["hitokoto-api", "--import-requests", "--export-requests"])
            .is_err()
    );
}

#[test]
fn only_prefixed_fields_override_yaml_and_strings_preserve_their_type() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(".env"),
        "server.port=9000\nDEV=true\nHITOKOTO_API_NAME=00123\n",
    )
    .unwrap();
    let config = super::resolve(
        dir.path(),
        None,
        false,
        [
            ("server.port".into(), "9001".into()),
            ("HITOKOTO_SERVER.PORT".into(), "9002".into()),
            ("workers".into(), "6".into()),
            ("DEV".into(), "1".into()),
            ("HITOKOTO_TEST_SERVER__PORT".into(), "9003".into()),
            ("HITOKOTO_REDIS__USERNAME".into(), "false".into()),
            ("HITOKOTO_REDIS__PASSWORD".into(), "00001".into()),
            ("HITOKOTO_REDIS__HOST".into(), "".into()),
            ("HITOKOTO_REQUESTS__HOSTS".into(), "first, second".into()),
            ("HITOKOTO_SERVER__HOSTS".into(), "127.0.0.1,::1".into()),
            ("HITOKOTO_SERVER__COMPRESS_BODY".into(), "0".into()),
        ],
    )
    .unwrap();
    assert_eq!(config.server.port, 8000);
    assert!(!config.dev && !config.server.compress_body);
    assert_eq!(config.workers, 0);
    assert_eq!(config.api_name, "00123");
    assert_eq!(config.redis.username.as_deref(), Some("false"));
    assert!(config.redis.password.as_deref() == Some("00001"));
    assert!(config.redis.host.is_empty());
    assert_eq!(config.requests.hosts, ["first", "second"]);
    assert_eq!(config.server.addresses().unwrap(), ["127.0.0.1", "::1"]);
    for key in [
        "HITOKOTO_DATA_DIR",
        "HITOKOTO_TEST_BINARY",
        "HITOKOTO_BANNER",
        "HITOKOTO_NO_UPDATE_CHECK",
    ] {
        assert!(!super::setting_name(key));
    }
}

#[test]
fn malformed_typed_values_are_rejected_without_echoing_them() {
    let dir = tempfile::tempdir().unwrap();
    for (key, value) in [
        ("HITOKOTO_WORKERS", "65536"),
        ("HITOKOTO_DEV", "2"),
        ("HITOKOTO_SERVER__PORT", "bad-marker"),
        ("HITOKOTO_REQUESTS__HOSTS", "['a']"),
        ("HITOKOTO_SERVER__HOSTS", "[false]"),
        ("HITOKOTO_SERVER__HOSTS", ","),
    ] {
        let error = super::resolve(dir.path(), None, false, [(key.into(), value.into())])
            .err()
            .unwrap();
        assert!(!error.to_string().contains(value));
    }
}

#[test]
fn process_can_set_port_without_any_yaml() {
    let dir = tempfile::tempdir().expect("test directory");
    let config = super::resolve(
        dir.path(),
        None,
        false,
        [
            ("HITOKOTO_SERVER__PORT".into(), "8008".into()),
            ("HITOKOTO_SERVER__ACCEPT".into(), "primary".into()),
            ("HITOKOTO_WORKERS".into(), "2".into()),
            ("HITOKOTO_DEV".into(), "1".into()),
            ("HITOKOTO_SENTENCES__LOCAL_DIR".into(), "fixture".into()),
            ("HITOKOTO_SENTENCES__INTEGRITY".into(), "auto".into()),
            ("HITOKOTO_SENTENCES__TIMEOUT_MS".into(), "500".into()),
            ("HITOKOTO_SENTENCES__STARTUP_RETRIES".into(), "5".into()),
            ("HITOKOTO_SENTENCES__RELOAD_JITTER_MS".into(), "0".into()),
        ],
    )
    .expect("process");
    assert!(config.dev);
    assert_eq!(config.server.port, 8008);
    assert_eq!(config.sentences.timeout_ms, 500);
    assert_eq!(config.sentences.startup_retries, 5);
}

#[test]
fn statistics_and_telemetry_defaults_and_overrides() {
    let dir = tempfile::tempdir().unwrap();
    let defaults = super::resolve(dir.path(), None, false, []).unwrap();
    assert!(!defaults.dev && defaults.redis.host.is_empty());
    std::fs::write(
        dir.path().join("config.yml"),
        "management: false\ntelemetry: ignored\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join(".env"),
        "HITOKOTO_MANAGEMENT__ENABLED=true\n",
    )
    .unwrap();
    assert_eq!(defaults.requests.save_interval_ms, 10_000);
    let config = super::resolve(
        dir.path(),
        None,
        false,
        [
            ("HITOKOTO_REQUESTS__HOSTS".into(), r#"["a","a","b"]"#.into()),
            ("HITOKOTO_REQUESTS__SAVE_INTERVAL_MS".into(), "200".into()),
            ("HITOKOTO_TELEMETRY__ERROR".into(), "true".into()),
        ],
    )
    .unwrap();
    assert!(!super::setting_name("HITOKOTO_TELEMETRY__ERROR"));
    assert!(!super::setting_name("hitokoto_management__port"));
    assert_eq!(config.requests.hosts, ["a", "b"]);
    assert_eq!(config.requests.save_interval_ms, 200);
    for (key, value) in [
        ("HITOKOTO_REQUESTS__SAVE_INTERVAL_MS", "0"),
        ("HITOKOTO_REQUESTS__HOSTS", r#"[""]"#),
        ("HITOKOTO_REDIS__DATABASE", "-1"),
    ] {
        assert!(matches!(
            super::resolve(dir.path(), None, false, [(key.into(), value.into())]),
            Err(ConfigError::InvalidStatistics)
        ));
    }
}
