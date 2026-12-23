//! Generate the editor schema from the file-facing fields only.
use std::fs;

use schemars::generate::SchemaSettings;
use schemars::transform::RestrictFormats;

use super::Config;

const SCHEMA_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/config.schema.json");

fn schema() -> String {
    let schema = SchemaSettings::draft07()
        .with_transform(RestrictFormats::default())
        .into_generator()
        .into_root_schema_for::<Config>();
    let mut document = serde_json::to_value(schema).unwrap();
    // Editors can also associate a schema via an inline property.
    document["properties"]["$schema"] = serde_json::json!({"type": "string"});
    for (key, prefix) in [
        ("management", "HITOKOTO_MANAGEMENT__"),
        ("telemetry", "HITOKOTO_TELEMETRY__"),
        ("sentry", "HITOKOTO_SENTRY__"),
    ] {
        document["properties"][key] = serde_json::json!({
            "deprecated": true,
            "description": format!("Ignored in files. Use {prefix}* process environment variables only.")
        });
    }
    serde_json::to_string_pretty(&document).unwrap() + "\n"
}

#[test]
fn config_schema_is_current() {
    let checked_in = fs::read_to_string(SCHEMA_PATH)
        .unwrap()
        .replace("\r\n", "\n");
    assert_eq!(
        checked_in,
        schema(),
        "regenerate with cargo test --lib write_config_schema -- --ignored"
    );
}

#[test]
#[ignore = "explicitly regenerate the checked-in editor schema"]
fn write_config_schema() {
    fs::write(SCHEMA_PATH, schema()).unwrap();
}
