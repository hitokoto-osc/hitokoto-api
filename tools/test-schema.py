"""Validate the generated draft-07 editor schema and its examples."""

import json
import unittest
from pathlib import Path

import yaml
from jsonschema import Draft7Validator

ROOT = Path(__file__).resolve().parents[1] / "crates/hitokoto-api"


class Schema(unittest.TestCase):
    def test_editor_config(self):
        schema = json.loads((ROOT / "config.schema.json").read_bytes())
        Draft7Validator.check_schema(schema)
        check = Draft7Validator(schema)
        example = (ROOT / "config.example.yml").read_text(encoding="utf8")
        self.assertEqual(
            example.splitlines()[0],
            "# yaml-language-server: $schema=./config.schema.json",
        )
        check.validate(yaml.safe_load(example))
        check.validate({})
        check.validate(
            {
                "$schema": "./config.schema.json",
                "server": {"port": 0, "hosts": ["::1"]},
                "sentences": {"integrity": "auto", "reload_jitter_ms": None},
                "redis": {"username": "00123"},
            }
        )
        for invalid in [
            {"data_dir": "."},
            {"stats_command": "Export"},
            {"server": {"host": "localhost"}},
            {"server": {"hosts": ["8000"]}},
            {"server": {"port": 65536}},
            {"server": {"accept": "reuseport"}},
            {"sentences": {"root": "."}},
            {"sentences": {"integrity": "off"}},
            {"sentences": {"timeout_ms": 0}},
            {"requests": {"save_interval_ms": 2147483648}},
            {"requests": {"hosts": [" "]}},
            {"redis": {"database": -1}},
            {"redis": {"username": 123}},
            {"dev": "false"},
        ]:
            with self.subTest(invalid=invalid):
                self.assertFalse(check.is_valid(invalid))


if __name__ == "__main__":
    unittest.main()
