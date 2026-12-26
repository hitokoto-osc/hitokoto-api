"""Observe real outbound requests without using an external collector."""
import http.client
import json
import os
import queue
import subprocess
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from support import SNAPSHOT, ApiTest, port, serving

INGEST = "/ingest/v1/snapshot"
MARKER = "fixture-marker"


class Receiver(BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        self.server.received.put((time.monotonic(), self.path, self.headers, body))
        if self.server.hold:
            self.server.resume.wait(10)
        self.send_response(self.server.status)
        if self.server.status == 302:
            self.send_header("Location", "/unexpected")
        self.end_headers()

    do_GET = do_POST

    def log_message(self, *args):
        pass


class SnapshotPush(ApiTest):
    def setUp(self):
        super().setUp()
        server = ThreadingHTTPServer(("127.0.0.1", 0), Receiver)
        server.received = queue.Queue()
        server.hold = False
        server.resume = threading.Event()
        server.status = 204
        self.server = server
        self.url = f"http://127.0.0.1:{server.server_port}"
        self.options = dict(
            MANAGEMENT__PUSH_URL=self.url,
            MANAGEMENT__PUSH_TOKEN=MARKER,
            MANAGEMENT__PUSH_INTERVAL_SECS=1,
        )
        self.enterContext(serving(server))
        self.addCleanup(self.stop)
        self.addCleanup(server.resume.set)

    def receive(self, marker=MARKER):
        when, path, headers, body = self.server.received.get(timeout=20)
        self.assertEqual(path, INGEST)
        self.assertEqual(headers["Content-Type"], "application/json")
        self.assertTrue(headers.get_all("Authorization") == ["Bearer " + marker])
        self.assertNotIn(marker.encode(), body)
        data = json.loads(body)
        self.assertIsNotNone(data["durable"])
        self.assertIsNotNone(data["sample"])
        return when, data

    def test_process_only_no_url_no_worker(self):
        (self.root / "config.yml").write_text(
            f"management: {{push_url: '{self.url}', push_token: {MARKER}}}\n"
        )
        (self.root / ".env").write_text(
            f"HITOKOTO_MANAGEMENT__PUSH_URL={self.url}\n"
            f"HITOKOTO_MANAGEMENT__PUSH_TOKEN={MARKER}\n"
        )
        self.start(MANAGEMENT__PUSH_INTERVAL_SECS=1, MANAGEMENT__PUSH_TOKEN=MARKER,
                   MANAGEMENT__ENABLED="true", MANAGEMENT__PORT=port())
        with self.assertRaises(queue.Empty):
            self.server.received.get(timeout=3)
        self.stop()
        self.assertTrue(self.server.received.empty())
        # File settings cannot supply a missing credential either.
        with self.command(MANAGEMENT__PUSH_URL=self.url, stderr=subprocess.PIPE) as child:
            _, stderr = child.communicate(timeout=30)
            self.assertEqual(child.returncode, 1)
            self.assertIn(b"ignoring management", stderr)
            self.assertNotIn(MARKER.encode(), stderr)

    def test_waits_for_checkpoint_before_sending(self):
        self.start(**self.options, REQUESTS__SAVE_INTERVAL_MS=600000)
        with self.assertRaises(queue.Empty):
            self.server.received.get(timeout=3)
        self.stop()
        if os.name != "nt":
            _, final = self.receive()
            self.assertEqual(final["sample"]["sample_seq"], final["durable"]["through_sample_seq"])
            self.assertTrue(self.server.received.empty())

    def test_default_period_and_get_contract(self):
        private = port()
        self.start(MANAGEMENT__PUSH_URL=self.url + "/", MANAGEMENT__PUSH_TOKEN=MARKER,
                   MANAGEMENT__ENABLED="true", MANAGEMENT__PORT=private)
        first, sent = self.receive()
        conn = http.client.HTTPConnection("127.0.0.1", private, timeout=5)
        try:
            conn.request("GET", SNAPSHOT)
            pulled = json.loads(conn.getresponse().read())
        finally:
            conn.close()
        self.assertEqual(sent.keys(), pulled.keys())
        for key in ["schema_version", "version", "server_id", "pending_import"]:
            self.assertEqual(sent[key], pulled[key])
        for key in ["requests", "server_status", "sample", "durable"]:
            self.assertEqual(sent[key].keys(), pulled[key].keys())
        self.assertLessEqual(len(sent["anchors"]), 12)
        self.assertEqual(sent["sample"]["instance_id"], pulled["sample"]["instance_id"])
        second, newer = self.receive()
        self.assertAlmostEqual(second - first, 6, delta=2)
        self.assertGreater(newer["sample"]["sample_seq"], sent["sample"]["sample_seq"])
        self.assertEqual(newer["sample"]["process"]["all"], 1)

    def test_rotation_skips_missing_file_and_does_not_follow_redirects(self):
        path = self.root / "fixture.txt"
        path.write_text(MARKER + "\n")
        self.server.status = 302
        self.start(MANAGEMENT__PUSH_URL=self.url, MANAGEMENT__PUSH_TOKEN_FILE=path,
                   MANAGEMENT__PUSH_INTERVAL_SECS=1)
        self.receive()
        path.unlink()
        with self.assertRaises(queue.Empty):
            self.server.received.get(timeout=2.5)
        self.server.status = 204
        path.write_text("  replacement\n")
        self.receive("replacement")

    def test_unavailable_receiver_does_not_block_api(self):
        self.server.status = 503
        self.server.hold = True
        self.start(**self.options, WORKERS=1)
        self.receive()
        start = time.monotonic()
        self.request()
        self.assertLess(time.monotonic() - start, 3)
        self.server.resume.set()
        self.receive()
        self.request(SNAPSHOT, 404)

    @unittest.skipIf(os.name == "nt", "terminate() bypasses graceful shutdown on Windows")
    def test_shutdown_cancels_inflight_and_flushes_new_durable_cursor(self):
        self.server.hold = True
        self.start(**self.options)
        _, first = self.receive()
        for _ in range(3):
            self.request()
        start = time.monotonic()
        self.stop()
        self.assertLess(time.monotonic() - start, 6)
        _, last = self.receive()
        self.assertGreater(last["sample"]["sample_seq"], first["sample"]["sample_seq"])
        self.assertEqual(last["durable"]["through_sample_seq"], last["sample"]["sample_seq"])
        self.assertEqual(last["durable"]["last_second"], last["sample"]["sampled_at_s"])
        self.assertEqual(last["sample"]["process"]["all"], 4)
        self.assertEqual(last["requests"]["all"]["total"], 4)
        self.assertTrue(self.server.received.empty())
