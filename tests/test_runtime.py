"""Process-level checks for listeners, settings, counter persistence and rollback."""

import json
import socket
import socketserver
import time
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime

from support import HOST, ApiTest, port, read, serving


class Runtime(ApiTest):
    def test_connections_and_counts(self):
        for mode in ["primary", "shared"]:
            self.start(SERVER__ACCEPT=mode, WORKERS=2)
            time.sleep(1.5)
            before = self.counts()["all"]["total"]
            with ThreadPoolExecutor(max_workers=10) as pool:
                list(pool.map(self.request, ["/"] * 40))
            self.until(
                lambda start=before: self.counts()["all"]["total"] >= start + 41,
                timeout=10,
            )
            self.assertLessEqual(self.counts()["all"]["total"], before + 70)
            self.stop()

    def test_invalid_settings(self):
        for mode in ["reuseport", "nope"]:
            self.check_exit(1, SERVER__ACCEPT=mode)
        self.check_exit(1, SERVER__HOSTS="8000")
        self.check_exit(2, "--server.port=8025")

    def test_listener_binding(self):
        if not socket.has_ipv6:
            self.skipTest("IPv6 unavailable")
        both = {"SERVER__HOSTS": '["127.0.0.1","::1"]'}
        with socket.socket(socket.AF_INET6) as reserved:
            try:
                reserved.bind(("::1", self.port))
            except OSError:
                self.skipTest("IPv6 loopback unavailable")
            reserved.listen()
            self.check_exit(1, **both)
        self.start()
        with self.assertRaises(ConnectionRefusedError):
            self.request(address="::1")
        self.stop()
        self.start(**both)
        self.request(address="::1", headers={"Host": HOST})
        self.until(lambda: self.host_total() == 1)

    def test_dotenv_and_cli(self):
        config = self.root / "custom.yml"
        config.write_text("api_name: from-yaml\nserver:\n  port: 0\n")
        (self.root / ".env").write_text(
            "HITOKOTO_API_NAME=00123\nHITOKOTO_SERVER__PORT=8027\nHITOKOTO_DEV=false\n"
        )
        self.start("-c", config, "-D", API_NAME=None)
        self.assertEqual(self.get("/test")["server_id"], "00123")
        self.stop()
        self.start("-c", config, "-D", API_NAME=None, DEV="false")
        self.request("/test", 404)

    def test_dev_routes(self):
        self.start()
        self.request("/test", 404)
        self.request("/crash", 404)
        self.stop()
        self.start(DEV=1)
        body = self.get("/test?c=a&c=b", headers={"Cookie": "private-marker"})
        self.assertEqual(body["hostname"], "127.0.0.1")
        self.assertEqual(body["queryParams"]["c"], ["a", "b"])
        self.assertEqual(body["queryLength"], 2)
        self.assertNotIn("cookie", body["header"])
        self.request("/crash", 500, headers={"Host": HOST})
        self.until(lambda: self.host_total() == 1)
        self.request("/ping")

    def test_restart(self):
        self.start()
        for _ in range(30):
            self.request(headers={"Host": HOST})
        self.until(lambda: self.host_total() == 30)
        before = self.counts()["all"]["total"]
        self.assertGreaterEqual(before, 30)
        time.sleep(0.6)
        self.stop()
        self.start()
        self.assertGreaterEqual(self.counts()["all"]["total"], before)
        self.assertEqual(self.host_total(), 30)

    def test_export_and_history(self):
        path = self.root / "requests.json"
        path.write_text(json.dumps({"all": 400, "hosts": {HOST: 70}}))
        self.start()
        self.check_exit(1, "--export-requests")
        body = self.get("/status")
        self.assertEqual(set(body["requests"]), {"all", "hosts"})
        host = body["requests"]["hosts"][HOST]
        self.assertEqual((host["total"], host["past_minute"]), (70, 0))
        self.assertGreater(body["server_status"]["memory"]["usage"], 0)
        self.assertEqual(len(body["server_status"]["load"]), 3)
        self.request("/missing", 404, headers={"Host": HOST})
        self.request("/status", headers={"Host": HOST})
        self.request(headers={"Host": HOST + ":" + str(self.port)})
        self.until(lambda: self.host_total() == 72)
        time.sleep(0.6)
        self.stop()
        self.start()
        saved = self.counts()
        host = saved["hosts"][HOST]
        self.assertEqual(host["total"], 72)
        for key in ["past_minute", "past_hour", "past_day"]:
            self.assertEqual(host[key], 2)
        self.assertGreaterEqual(saved["all"]["total"], 402)
        self.assertGreater(saved["coverage"]["hosts"][HOST]["past_minute"], 0)
        self.assertNotIn("five_minutes_map", host)
        for group in [saved, saved["coverage"]]:
            self.assertEqual(len(group["all"]["five_minutes_map"]), 5)
            for series in [group["all"], group["hosts"][HOST]]:
                self.assertEqual(len(series["day_map"]), 24)
                self.assertEqual(sum(series["day_map"]), series["past_day"])
                for values in series.values():
                    for n in values if isinstance(values, list) else [values]:
                        self.assertIs(type(n), int)
                        self.assertGreaterEqual(n, 0)
        self.stop()
        self.check_exit(0, "--export-requests")
        exported = read(path)
        self.assertEqual(exported["hosts"][HOST], 72)
        datetime.fromisoformat(exported["saved_at"])

    def test_uncommitted_counts(self):
        self.start(REQUESTS__SAVE_INTERVAL_MS=600000)
        self.request(headers={"Host": HOST})
        self.until(lambda: self.host_total() == 1)
        self.proc.kill()
        self.proc.wait(timeout=15)
        self.proc = None
        self.start()
        self.assertNotIn(HOST, self.counts()["hosts"])

    def test_redis_import_only_once(self):
        reads = []

        class Redis(socketserver.StreamRequestHandler):
            def handle(self):
                self.connection.settimeout(5)
                expected = b"*3\r\n$4\r\nMGET\r\n$14\r\ncache:requests\r\n$20\r\ncache:requests:hosts\r\n"
                if self.rfile.read(len(expected)) == expected:
                    reads.append(True)
                    hosts = json.dumps({HOST: 85}).encode()
                    self.wfile.write(
                        b"*2\r\n$3\r\n500\r\n$%d\r\n%s\r\n" % (len(hosts), hosts)
                    )

        redis_port = port()
        redis = {"REDIS__HOST": "127.0.0.1", "REDIS__PORT": redis_port}
        self.start(**redis)
        self.assertEqual(self.request("/status")[1]["x-hitokoto-history"], "pending")
        self.request(headers={"Host": HOST})
        self.until(lambda: self.host_total() == 1)
        time.sleep(0.6)
        self.stop()
        with serving(socketserver.TCPServer(("127.0.0.1", redis_port), Redis)):
            for _ in range(2):
                self.start(**redis)
                self.until(lambda: self.host_total() == 86)
                self.assertEqual(self.counts()["hosts"][HOST]["past_minute"], 1)
                time.sleep(0.5)
                self.stop()
        self.assertEqual(len(reads), 1)
