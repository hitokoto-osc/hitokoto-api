"""Read real hourly snapshots across process and writer generation changes."""
import http.client
import json
import os
from pathlib import Path
import shutil
import socketserver
import subprocess
import tempfile

from support import (
    OTHER_SITE, REDIS_HISTORY_QUERY, REQUESTS_DB, REQUESTS_JSON, SNAPSHOT,
    ApiTest, port, serving,
)


class Snapshots(ApiTest):
    @classmethod
    def setUpClass(cls):
        # Generate both databases using a test-only clock in the Rust sampler.
        # Keep the production executable and the machine clock untouched.
        tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(tmp.cleanup)
        cls.fixtures = Path(tmp.name)
        subprocess.run(
            ["cargo", "test", "--locked", "--lib",
             "requests::service::tests::write_anchor_fixture", "--", "--ignored", "--exact"],
            cwd=Path(__file__).resolve().parents[1],
            env={**os.environ, "HITOKOTO_TEST_ANCHOR_DIR": tmp.name},
            check=True,
        )

    def load_fixture(self, name):
        shutil.copyfile(self.fixtures / name / REQUESTS_DB, self.root / REQUESTS_DB)
        self.private = port()

    def launch(self, *, pending_import=False, **settings):
        self.start(MANAGEMENT__ENABLED="true", MANAGEMENT__PORT=self.private, **settings)
        view = None

        def ready():
            nonlocal view
            view = self.snapshot()
            sample = view["sample"]
            # A committed tick can precede the readiness ping. Redis import
            # can also clear the sample and receipt between polls.
            return (
                view["pending_import"] == pending_import
                and sample is not None
                and sample["process"]["all"] >= 1
                and view["durable"] is not None
            )

        self.until(ready)
        return view

    def snapshot(self):
        conn = http.client.HTTPConnection("127.0.0.1", self.private, timeout=5)
        try:
            conn.request("GET", SNAPSHOT)
            response = conn.getresponse()
            self.assertEqual(response.status, 200)
            data = json.loads(response.read())
            self.assertEqual(data["schema_version"], 1)
            return data
        finally:
            conn.close()

    def test_oldest_eviction_and_original_receipts_across_restarts(self):
        self.load_fixture("local")
        first = self.launch()
        self.assertEqual(len(first["anchors"]), 12)
        self.assertEqual(first["sample"]["process"]["all"], 1)
        self.assertEqual(first["sample"]["lifetime"]["all"], 16)
        # A real UTC boundary during the test may legitimately evict one more.
        saved = [a for a in first["anchors"] if a["generation"] == 1]
        self.assertEqual([a["sampled_at_s"] for a in saved],
                         [h * 3600 for h in range(16 - len(saved), 16)])
        self.assertGreaterEqual(len(saved), 11)
        for a in saved:
            hour = a["sampled_at_s"] // 3600
            self.assertEqual(a["instance_id"], first["sample"]["instance_id"])
            self.assertEqual(a["sample_seq"], hour)
            self.assertFalse(a["pending_import"])
            self.assertEqual(a["lifetime"], {"all": hour, "sites": {OTHER_SITE: hour}})
            self.assertEqual(a["process"], a["lifetime"])
            batch = (hour + 2) // 3
            self.assertEqual(a["durable"], {
                "generation": 1, "sequence": batch,
                "through_sample_seq": batch * 3, "last_second": batch * 3 * 3600,
            })
        self.stop()
        after = self.launch()
        self.assertGreater(after["sample"]["generation"], first["sample"]["generation"])
        self.assertEqual(after["durable"]["generation"], after["sample"]["generation"])
        retained = [a for a in after["anchors"] if a["generation"] == 1]
        self.assertGreaterEqual(len(retained), 11)
        self.assertEqual(retained, saved[-len(retained):])

    def test_explicit_import_invalidates_persisted_anchors(self):
        self.load_fixture("local")
        (self.root / REQUESTS_JSON).write_text(json.dumps({"all": 500}))
        self.check_exit(0, "--import-requests")
        after = self.launch()
        self.assertEqual(after["sample"]["lifetime"]["all"], 501)
        self.assertFalse(any(a["generation"] == 1 for a in after["anchors"]))

    def test_redis_import_invalidates_persisted_anchors(self):
        class Redis(socketserver.StreamRequestHandler):
            def handle(self):
                self.connection.settimeout(5)
                if self.rfile.read(len(REDIS_HISTORY_QUERY)) == REDIS_HISTORY_QUERY:
                    self.wfile.write(b"*2\r\n$3\r\n500\r\n$2\r\n{}\r\n")

        self.load_fixture("pending")
        before = self.launch(pending_import=True)
        self.assertEqual(len(before["anchors"]), 12)
        self.assertTrue(all(a["pending_import"] for a in before["anchors"]))
        self.stop()
        with serving(socketserver.TCPServer(("127.0.0.1", 0), Redis)) as redis:
            imported = self.launch(REDIS__HOST="127.0.0.1", REDIS__PORT=redis.server_address[1])
            self.assertFalse(any(a["pending_import"] for a in imported["anchors"]))
            self.stop()
        after = self.launch()
        self.assertGreaterEqual(after["sample"]["lifetime"]["all"], 515)
        self.assertTrue(all(a["generation"] > before["sample"]["generation"]
                            for a in after["anchors"]))
