"""Check the business/management boundary with real loopback listeners."""
import hashlib
import http.client
import json
import socket
import subprocess
import time

from support import HOST, OTHER_SITE, SNAPSHOT, ApiTest, port


class Management(ApiTest):
    def admin(self, path, expected=200, method="GET", accept="*/*"):
        conn = http.client.HTTPConnection("127.0.0.1", self.private, timeout=5)
        try:
            conn.request(method, path, headers={"Accept": accept})
            reply = conn.getresponse()
            self.assertEqual(reply.status, expected)
            self.assertNotIn("Access-Control-Allow-Origin", reply.headers)
            self.assertNotIn("X-Server-Id", reply.headers)
            if expected == 405:
                self.assertEqual(reply.headers.get_all("Allow"), ["GET"])
            if expected == 200:
                self.assertEqual(reply.headers["Cache-Control"], "no-store")
                if path == SNAPSHOT:
                    self.assertEqual(reply.headers["Content-Type"], "application/json")
                if path == "/metrics":
                    self.assertEqual(reply.headers["Vary"], "Accept")
            return reply.headers.get("Content-Type"), reply.read().decode()
        finally:
            conn.close()

    def snapshot(self):
        return json.loads(self.admin(SNAPSHOT)[1])

    def test_embedded_favicon_uses_business_middleware(self):
        self.private = port()
        self.start(MANAGEMENT__ENABLED="true", MANAGEMENT__PORT=self.private)
        self.admin("/favicon.ico", 404)
        for method in ["GET", "HEAD"]:
            _, headers, body = self.request(
                "/favicon.ico", method=method,
                headers={"Host": HOST, "Accept-Encoding": "gzip", "X-Server-Id": "spoofed"},
            )
            self.assertEqual(headers["Content-Type"], "image/x-icon")
            self.assertEqual(headers["Cache-Control"], "public, max-age=86400")
            self.assertEqual(headers["Content-Length"], "9662")
            self.assertNotIn("Content-Encoding", headers)
            self.assertEqual(headers["X-Server-Id"], "sh-01-X23Hwoc")
            if method == "GET":
                self.assertEqual(
                    hashlib.sha256(body).hexdigest(),
                    "c0c93a62f8bb1085135a3f71290540ffa185c03f194269142468aa9d175efe3d",
                )
            else:
                self.assertEqual(body, b"")
        self.request("/favicon.ico", 405, method="POST")
        # The readiness ping, two icon reads and one rejected method all count.
        self.until(lambda: self.snapshot()["requests"]["all"]["total"] == 4)
        self.assertEqual(self.snapshot()["requests"]["hosts"][HOST]["total"], 2)
        _, metrics = self.admin("/metrics")
        self.assertIn('hitokoto_http_requests_total{route="unknown",code_class="2xx"} 2', metrics)
        self.assertIn('hitokoto_http_requests_total{route="unknown",code_class="4xx"} 1', metrics)
        self.assertNotIn("favicon", metrics)

    def test_disabled_and_file_overrides(self):
        self.private = port()
        (self.root / "config.yml").write_text(
            "management: {enabled: true}\ntelemetry: {error: false}\n"
        )
        (self.root / ".env").write_text("HITOKOTO_MANAGEMENT__ENABLED=true\n")
        self.start(MANAGEMENT__PORT=self.private)
        with self.assertRaises(ConnectionRefusedError):
            self.snapshot()
        self.request("/metrics", 404)
        self.request(SNAPSHOT, 404)

    def test_server_id_consistency_and_fallback(self):
        for configured, expected in [
            ("00123", "00123"),
            ("", "unallocated"),
            ("bad\r\nInjected: yes", "unallocated"),
        ]:
            with self.subTest(expected=expected):
                self.private = port()
                self.start(
                    API_NAME=configured,
                    MANAGEMENT__ENABLED="true",
                    MANAGEMENT__PORT=self.private,
                )
                _, headers, body = self.request("/status")
                self.assertEqual(headers.get_all("X-Server-Id"), [expected])
                self.assertNotIn("Injected", headers)
                self.assertEqual(json.loads(body)["server_id"], expected)
                self.assertEqual(self.snapshot()["server_id"], expected)
                self.stop()

    def test_retired_telemetry_keys_warn_once_without_values(self):
        keys = ["TELEMETRY__DEBUG", "TELEMETRY__ERROR", "TELEMETRY__PERFORMANCE"]
        (self.root / ".env").write_text("HITOKOTO_TELEMETRY__ERROR=true\n")
        for selected in [[], *[[key] for key in keys], keys]:
            with self.subTest(selected=selected):
                options = {key: "private-marker" for key in selected}
                with self.command(
                    MANAGEMENT__ENABLED="true", MANAGEMENT__PORT=0,
                    stderr=subprocess.PIPE, **options
                ) as child:
                    _, stderr = child.communicate(timeout=30)
                    self.assertEqual(child.returncode, 1)
                self.assertEqual(stderr.count(b"deprecated and ignored"), int(bool(selected)))
                self.assertNotIn(b"private-marker", stderr)

    def test_sentry_is_process_only_and_migration_never_copies_dsn(self):
        marker = "private-marker"
        (self.root / "config.json").write_text(json.dumps({
            "SeNtRy": {"dsn": marker}, "telemetry": False, "management": None,
        }))
        (self.root / ".env").write_text("HITOKOTO_SENTRY__DSN=" + marker + "\n")
        with self.command(
            MANAGEMENT__ENABLED="true", MANAGEMENT__PORT=0, stderr=subprocess.PIPE
        ) as child:
            _, stderr = child.communicate(timeout=30)
            self.assertEqual(child.returncode, 1)
        self.assertEqual(stderr.count(b"ignoring management/telemetry/sentry"), 1)
        self.assertNotIn(marker.encode(), stderr)
        self.assertNotIn(b"HITOKOTO_SENTRY__DSN", stderr)
        self.assertNotIn(marker, (self.root / "config.yml").read_text())
        self.assertIn(marker, (self.root / "config.json").read_text())
        (self.root / "config.yml").write_text("sentry: false\n")
        with self.command(
            SENTRY__DSN=marker, MANAGEMENT__ENABLED="true", MANAGEMENT__PORT=0,
            stderr=subprocess.PIPE,
        ) as child:
            _, stderr = child.communicate(timeout=30)
            self.assertEqual(child.returncode, 1)
        self.assertEqual(stderr.count(b"ignoring management/telemetry/sentry"), 1)
        # The explicit test opt-out takes precedence over a malformed override.
        self.assertNotIn(b"HITOKOTO_SENTRY__DSN", stderr)
        self.assertNotIn(marker.encode(), stderr)

    def test_invalid_port_and_bind_collision(self):
        self.check_exit(1, MANAGEMENT__ENABLED="true", MANAGEMENT__PORT=0)
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            sock.listen()
            self.check_exit(1, MANAGEMENT__ENABLED="true", MANAGEMENT__PORT=sock.getsockname()[1])

    def test_all_sites_are_bounded_and_process_counters_reset(self):
        self.private = port()
        options = dict(
            MANAGEMENT__ENABLED="true",
            MANAGEMENT__PORT=self.private,
            REQUESTS__HOSTS=json.dumps([
                HOST, "international.v1.hitokoto.cn", "api.a632079.me",
                "legacy.api.a632079.me", "api.hitokoto.cn", "sslapi.hitokoto.cn",
                "not-a-label.invalid",
            ]),
        )
        self.start(**options)
        self.request("/", headers={"Host": "not-a-label.invalid"})
        self.until(lambda: self.snapshot()["requests"]["all"]["total"] == 2)
        self.until(lambda: self.snapshot()["durable"] is not None and
                   self.snapshot()["durable"]["through_sample_seq"] >= 1)
        _, data = self.admin("/metrics")
        self.assertNotIn("not-a-label", data)
        self.assertEqual(sum(not line.startswith("#") for line in data.splitlines()), 92)
        sample = self.snapshot()["sample"]
        self.until(lambda: self.snapshot()["durable"]["through_sample_seq"] >= sample["sample_seq"])
        self.stop()
        self.start(**options)
        self.until(lambda: self.snapshot()["sample"] is not None)
        after = self.snapshot()["sample"]
        self.assertEqual(after["instance_id"], sample["instance_id"])
        self.assertGreater(after["generation"], sample["generation"])
        self.assertEqual(after["process"]["all"], 1)
        self.assertEqual(after["lifetime"]["all"], 3)

    def test_private_traffic_is_invisible(self):
        self.private = port()
        self.start(MANAGEMENT__ENABLED="true", MANAGEMENT__PORT=self.private)
        self.request("/", headers={"Host": HOST})
        self.request("/not-a-label", 404, headers={"Host": HOST + ":80"})
        self.request("/status", 405, method="DELETE")
        for path in ["/metrics", SNAPSHOT]:
            for method in ["HEAD", "POST", "DELETE", "OPTIONS"]:
                self.admin(path, 405, method)
        self.admin("/ping", 404)
        self.admin("/metrics", 406, accept="application/xml")
        self.until(lambda: self.snapshot()["requests"]["all"]["total"] == 4)
        self.until(lambda: self.snapshot()["durable"] is not None)
        snap = self.snapshot()
        self.assertEqual(set(snap), {
            "schema_version", "server_id", "version", "system_sampled_at_s",
            "server_status", "requests", "pending_import", "sample", "anchors", "durable",
        })
        self.assertEqual(snap["schema_version"], 1)
        self.assertEqual(set(snap["server_status"]), {"memory", "load", "hitokoto"})
        self.assertEqual(set(snap["server_status"]["hitokoto"]), {"category", "total", "last_updated"})
        self.assertIn("coverage", snap["requests"])
        self.assertNotIn("total", snap["requests"]["coverage"]["all"])
        self.assertNotIn("five_minutes_map", snap["requests"]["coverage"]["hosts"][HOST])
        self.assertEqual(snap["sample"]["process"], {"all": 4, "sites": {HOST: 1, OTHER_SITE: 3}})
        self.assertEqual(snap["sample"]["process"], snap["sample"]["lifetime"])
        self.assertLessEqual(snap["durable"]["through_sample_seq"], snap["sample"]["sample_seq"])
        for _ in range(10):
            self.snapshot()
            self.admin("/metrics")
        content, data = self.admin("/metrics")
        self.assertIn("text/plain; version=0.0.4", content)
        self.assertNotIn("# EOF", data)
        self.assertNotIn("not-a-label", data)
        self.assertIn('hitokoto_http_requests_total{route="unknown",code_class="4xx"} 1', data)
        self.assertIn('hitokoto_http_requests_total{route="status",code_class="4xx"} 1', data)
        self.assertIn(f'hitokoto_site_requests_total{{site="{OTHER_SITE}"}} 3', data)
        self.assertIn('hitokoto_http_request_duration_seconds_count{route="sentence"} 1', data)
        content, data = self.admin("/metrics", accept="application/openmetrics-text;version=1.0.0")
        self.assertIn("application/openmetrics-text", content)
        self.assertTrue(data.endswith("# EOF\n"))
        self.assertIn("# TYPE hitokoto_http_requests counter", data)
        self.assertLessEqual(sum(not line.startswith("#") for line in data.splitlines()), 92)
        time.sleep(1.1)
        self.assertEqual(self.snapshot()["requests"]["all"]["total"], 4)
