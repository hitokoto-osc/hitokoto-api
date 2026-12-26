"""Offline regression checks. Requires full history, tags and git-cliff 2.14.2."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import release_notes as notes


SIGNING = "Fixture signing status."


class ReleaseNotes(unittest.TestCase):
    def test_published_tags(self):
        for tag, base, expected in [
            ("v3.0.0", "v2.0.0", "Mirror sentence bundles"),
            ("v3.1.0", "v3.0.0", "Persist twelve confirmed hourly snapshot anchors"),
            ("v3.2.0", "v3.1.0", "Push node snapshots"),
        ]:
            with self.subTest(tag=tag):
                body = notes.render(tag, SIGNING)
                intro, changes = body.split(f"## Changelog for {tag}")
                self.assertTrue(intro.startswith("> [!IMPORTANT]"))
                self.assertIn(expected, changes)
                self.assertIn(f"/compare/{base}...{tag}", changes)
                self.assertEqual(changes.count("### Features"), 1)
                self.assertNotIn("Bump version", changes)
                self.assertNotIn("Prepare Hitokoto", changes)
                self.assertNotIn("Merge pull request", body)
                self.assertNotIn("This Rust release serves quotes", body)
                self.assertEqual(body.count("SHA256SUMS"), 1)
                self.assertTrue(body.endswith(SIGNING + "\n"))
                if tag == "v3.0.0":
                    self.assertIn("Upgrading from v2?", intro)
                    self.assertIn("**Breaking**", changes)
                    self.assertNotIn("Sentry", body)
                    self.assertNotIn("-telemetry-", body)
                else:
                    self.assertNotIn("migration-rust", body)
                    self.assertNotIn("from v2", body)
                    self.assertEqual(body.count("HITOKOTO_SENTRY__ENABLED=false"), 1)
                if tag == "v3.1.0":
                    self.assertIn("Sentry", intro)
                    self.assertIn("-telemetry-", intro)
                    self.assertNotIn("opt-in error-only", body)
                if tag == "v3.2.0":
                    for item in ["/snapshot", "Moe v2.3.0", "rcodesign"]:
                        self.assertIn(item, intro)
                    self.assertNotIn("notarize macOS binaries", body)
                    self.assertNotIn("hourly snapshot anchors", body)
                    self.assertNotIn("#767", body)

    def test_preview_does_not_split_or_shorten_stable_notes(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            shutil.copy(notes.ROOT / "cliff.toml", root)

            def git(*args):
                subprocess.run(["git", "-c", "user.name=Test", "-c", "user.email=test@example.org",
                                "-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false", *args],
                               cwd=root, check=True, stdout=subprocess.DEVNULL)

            git("init", "-q")
            git("commit", "--allow-empty", "-m", "feat: previous feature")
            git("tag", "v3.2.0")
            git("commit", "--allow-empty", "-m", "perf: accelerate lookup")
            git("tag", "rust-preview-v3.3.0-1")
            git("commit", "--allow-empty", "-m", "fix: correct response")
            git("commit", "--allow-empty", "-m", "chore(release): bump version to 3.3.0")
            git("tag", "-a", "v3.3.0", "-m", "Release")
            with patch.object(notes, "ROOT", root):
                preview = notes.render("rust-preview-v3.3.0-1", SIGNING)
                stable = notes.render("v3.3.0", SIGNING)
            self.assertTrue(preview.startswith("## Changelog"))
            self.assertIn("Accelerate lookup", preview)
            self.assertNotIn("Correct response", preview)
            self.assertIn("### Bug Fixes", stable)
            self.assertIn("### Performance", stable)
            self.assertIn("Accelerate lookup", stable)
            self.assertIn("Correct response", stable)
            self.assertNotIn("Previous feature", stable)
            self.assertNotIn("Bump version", stable)


if __name__ == "__main__":
    unittest.main()
