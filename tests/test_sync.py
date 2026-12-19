"""Loopback mirror, hot publication, cold recovery and the v2 pointer format."""

import json
import shutil
import threading
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit

from support import NEW, OLD, ApiTest, port, read, serving


class Mirror(BaseHTTPRequestHandler):
    def do_GET(self):
        # Temporary paths may contain a Windows short name or a macOS symlink.
        root = self.server.bundle.resolve(strict=True)
        path = (root / urlsplit(self.path).path.lstrip("/")).resolve()
        if not path.is_relative_to(root) or not path.is_file():
            self.send_error(404)
            return
        data = path.read_bytes()
        self.send_response(200)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)
        if path.name == "version.json":
            self.server.seen.append(root)

    def log_message(self, *args):
        pass


class Sync(ApiTest):
    def setUp(self):
        super().setUp()
        self.pointer = self.root / "sentences/current"
        unavailable = f"http://127.0.0.1:{port()}/"
        self.offline = {
            "SENTENCES__LOCAL_DIR": "",
            "SENTENCES__INDEX_URL": unavailable + "version.json",
            "SENTENCES__FILES_URL": unavailable,
            "SENTENCES__STARTUP_RETRIES": 1,
        }

    def updated(self):
        return self.get("/status")["server_status"]["hitokoto"]["last_updated"]

    def test_no_source_or_snapshot(self):
        self.check_exit(1, **self.offline)

    def test_recover_previous(self):
        self.start()
        previous = read(self.pointer)
        self.stop()
        self.start(SENTENCES__LOCAL_DIR=NEW, SENTENCES__SYNC_CRON="* * * * * *")
        self.until(lambda: self.updated() == read(NEW / "version.json")["updated_at"])
        self.stop()
        current = read(self.pointer)
        (self.pointer.parent / current["dir"] / "sentences/a.json").write_bytes(
            b'[{"id":'
        )
        self.start(**self.offline)
        self.assertEqual(self.updated(), previous["updated_at"])
        self.assertEqual(read(self.pointer)["dir"], previous["dir"])

    def test_download_and_offline_start(self):
        with serving(ThreadingHTTPServer(("127.0.0.1", 0), Mirror)) as mirror:
            mirror.bundle = NEW
            mirror.seen = []
            base = f"http://127.0.0.1:{mirror.server_port}/"
            self.start(
                SENTENCES__LOCAL_DIR="",
                SENTENCES__INDEX_URL=base + "version.json",
                SENTENCES__FILES_URL=base,
                SENTENCES__INTEGRITY="required",
            )
            updated = self.updated()
            self.stop()
        pointer = read(self.pointer)
        self.assertEqual(pointer["bundle_version"], "1.0.1401")
        self.assertEqual(pointer["integrity"], "sha256")
        self.assertEqual(pointer["updated_at"], updated)
        self.assertEqual(pointer["dir"], f"snapshots/1.0.1401-{updated}")
        self.start(**self.offline, SENTENCES__INTEGRITY="required")
        self.assertEqual(self.updated(), updated)
        self.assertEqual(read(self.pointer), pointer)

    def test_hot_update_under_load(self):
        with serving(ThreadingHTTPServer(("127.0.0.1", 0), Mirror)) as mirror:
            mirror.bundle = OLD
            mirror.seen = []
            base = f"http://127.0.0.1:{mirror.server_port}/"
            (self.root / "config.yml").write_text("sentences:\n  local_dir: missing\n")
            custom = self.root / "custom.yml"
            custom.write_text(
                json.dumps(
                    {
                        "sentences": {
                            "index_url": base + "version.json",
                            "files_url": base,
                            "sync_cron": "* * * * * *",
                            "integrity": "auto",
                        }
                    }
                )
            )
            self.start(
                "-c", custom, SENTENCES__LOCAL_DIR=None, SENTENCES__INTEGRITY=None
            )
            self.assertEqual(self.updated(), read(OLD / "version.json")["updated_at"])
            done = threading.Event()

            def load():
                count = 0
                while not done.is_set():
                    self.request()
                    count += 1
                return count

            updated = read(NEW / "version.json")["updated_at"]
            with ThreadPoolExecutor(max_workers=4) as pool:
                futures = [pool.submit(load) for _ in range(4)]
                try:
                    mirror.bundle = NEW
                    self.until(lambda: self.updated() == updated)
                finally:
                    done.set()
                for future in futures:
                    self.assertGreater(future.result(), 0)
            self.request("/?c=l", 400)
            bad = NEW.parent / "bad/unsupported-protocol"
            mirror.bundle = bad
            self.until(lambda: mirror.seen.count(bad) >= 2)
            self.assertEqual(self.updated(), updated)
            newer = shutil.copytree(NEW, self.root / "next")
            version = read(newer / "version.json")
            version.update(bundle_version="1.0.1402", updated_at=updated + 1000)
            (newer / "version.json").write_text(json.dumps(version))
            mirror.bundle = newer
            self.until(lambda: self.updated() == version["updated_at"])
            self.stop()
