"""Run the selected executable against isolated local data and loopback services."""

import contextlib
import http.client
import json
import os
import socket
import subprocess
import tempfile
import threading
import time
import unittest
from pathlib import Path

FIXTURES = Path(__file__).resolve().parent / "fixtures"
OLD = FIXTURES / "bundle/v1.0.0"
NEW = FIXTURES / "bundle/v1.0.1"
BINARY = Path(os.environ["HITOKOTO_TEST_BINARY"]).resolve(strict=True)
HOST = "v1.hitokoto.cn"
OTHER_SITE = "other"
SNAPSHOT = "/snapshot"
REQUESTS_JSON = "requests.json"
REQUESTS_DB = "requests.redb"
REDIS_HISTORY_QUERY = b"*3\r\n$4\r\nMGET\r\n$14\r\ncache:requests\r\n$20\r\ncache:requests:hosts\r\n"


def read(path):
    return json.loads(path.read_bytes())


def port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


@contextlib.contextmanager
def serving(server):
    with server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield server
        finally:
            server.shutdown()
            thread.join()


class ApiTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.port = port()
        self.proc = None
        self.addCleanup(self.stop)

    def command(self, *args, stderr=None, **options):
        env = {
            k: v for k, v in os.environ.items() if not k.upper().startswith("HITOKOTO_")
        }
        settings = {
            "DATA_DIR": self.root,
            "API_NAME": "sh-01-X23Hwoc",
            "SERVER__HOSTS": "127.0.0.1",
            "SERVER__PORT": self.port,
            "SENTENCES__LOCAL_DIR": OLD,
            "SENTENCES__INTEGRITY": "auto",
            "SENTENCES__RELOAD_JITTER_MS": 0,
            "REQUESTS__HOSTS": json.dumps([HOST]),
            "REQUESTS__SAVE_INTERVAL_MS": 100,
            "NO_UPDATE_CHECK": 1,
            "SENTRY__ENABLED": "false",
            **options,
        }
        env.update(
            {"HITOKOTO_" + k: str(v) for k, v in settings.items() if v is not None}
        )
        return subprocess.Popen(
            [BINARY, *args],
            cwd=self.root,
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=stderr,
        )

    def check_exit(self, code, *args, **options):
        with self.command(*args, **options) as child:
            try:
                self.assertEqual(child.wait(timeout=30), code)
            finally:
                if child.poll() is None:
                    child.kill()

    def start(self, *args, **options):
        self.assertIsNone(self.proc)
        self.proc = self.command(*args, **options)

        def ready():
            self.assertIsNone(self.proc.poll(), "server exited before readiness")
            try:
                return self.request("/ping")[0] == 200
            except ConnectionRefusedError:
                return False

        self.until(ready)

    def stop(self):
        if self.proc is not None:
            child, self.proc = self.proc, None
            with child:
                self.assertIsNone(child.poll(), "server exited unexpectedly")
                child.terminate()
                try:
                    code = child.wait(timeout=20)
                finally:
                    if child.poll() is None:
                        child.kill()
                if os.name != "nt":
                    self.assertEqual(code, 0)

    def until(self, check, timeout=30):
        deadline = time.monotonic() + timeout
        while not check():
            if time.monotonic() >= deadline:
                self.fail("condition did not converge")
            time.sleep(0.1)

    def request(
        self,
        path="/",
        expected=200,
        *,
        method="GET",
        headers=None,
        body=None,
        address="127.0.0.1",
    ):
        conn = http.client.HTTPConnection(address, self.port, timeout=15)
        try:
            conn.request(method, path, body=body, headers=headers or {})
            res = conn.getresponse()
            data = res.read()
            self.assertEqual(res.status, expected, (path, data[:256]))
            return res.status, res.headers, data
        finally:
            conn.close()

    def get(self, path="/", **kwargs):
        return json.loads(self.request(path, **kwargs)[2])

    def counts(self):
        return self.get("/status?coverage=1")["requests"]

    def host_total(self):
        return self.counts()["hosts"].get(HOST, {}).get("total", 0)
