"""Windows M5 harness. Run from the repository root, see tasks.md."""

import argparse
import http.client
import json
import os
import shutil
import socket
import subprocess
import sys
import threading
import time
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from statistics import median
from tempfile import TemporaryDirectory

import psutil

ROOT = Path(__file__).resolve().parents[2]
BUNDLES = ROOT / "tests/fixtures/bundle"
WORK = ROOT / "target/m5"
HOST = "127.0.0.1"
COUNT_HOST = "v1.hitokoto.cn"
MIB = 1024**2


def fixture(name):
    directory = BUNDLES / name
    return {
        "/" + p.relative_to(directory).as_posix(): p.read_bytes()
        for p in directory.rglob("*.json")
    }


OLD, NEW = fixture("v1.0.0"), fixture("v1.0.1")


class Mirror(BaseHTTPRequestHandler):
    def do_GET(self):
        content = self.server.bundle.get(self.path.split("?")[0])
        if content is None:
            self.send_error(404)
            return
        self.server.reads += 1
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(content)))
        self.end_headers()
        self.wfile.write(content)

    def log_message(self, *args):
        pass


def request(port, path, host=HOST, timeout=3):
    conn = http.client.HTTPConnection(HOST, port, timeout=timeout)
    try:
        conn.request("GET", path, headers={"Host": host})
        response = conn.getresponse()
        body = response.read()
        if response.status != 200 or not body:
            raise RuntimeError(f"{path} HTTP {response.status}")
        return body
    finally:
        conn.close()


def environment(directory):
    # No project paths, user overrides, proxies or JS runtimes on PATH.
    system = os.environ["SystemRoot"]
    return {
        "SystemRoot": system,
        "PATH": str(Path(system) / "System32"),
        "TEMP": str(directory),
        "TMP": str(directory),
        "HITOKOTO_NO_UPDATE_CHECK": "1",
        "HITOKOTO_DATA_DIR": str(directory),
    }


def ctrl_c(proc):
    # The server owns a dedicated hidden console. Attach only the helper to it.
    subprocess.run(
        [
            sys.executable,
            "-c",
            """
import ctypes, sys, time
k = ctypes.WinDLL("kernel32", use_last_error=True)
k.FreeConsole()
if not k.AttachConsole(int(sys.argv[1])):
    raise ctypes.WinError(ctypes.get_last_error())
if not k.SetConsoleCtrlHandler(None, True) or not k.GenerateConsoleCtrlEvent(0, 0):
    raise ctypes.WinError(ctypes.get_last_error())
time.sleep(0.2)
""",
            str(proc.pid),
        ],
        check=True,
    )
    if proc.wait(timeout=15) != 0:
        raise RuntimeError("unclean Rust exit")


@contextmanager
def server(kind, directory, port, origin, local=None):
    exe = {
        "node": [
            shutil.which("node"),
            Path(os.environ["HITOKOTO_V2_ROOT"]) / "apps/api/entry.ts",
        ],
        "bun": [WORK / "hitokoto-v2.exe"],
        "rust": [directory / "api.exe"],
    }[kind]
    config = {
        "server": {"hosts": [HOST], "port": port, "accept": "primary"},
        "workers": 2,
        "api_name": "m5",
        "requests": {"hosts": [COUNT_HOST], "save_interval_ms": 1000},
        "sentences": {
            "index_url": origin + "version.json",
            "files_url": origin,
            "integrity": "auto",
            "sync_cron": "*/3 * * * * *",
            "reload_jitter_ms": 0,
            "startup_retries": 1,
            "local_dir": str(local) if local else "",
        },
    }
    (directory / "config.yml").write_text(json.dumps(config))
    hidden = subprocess.STARTUPINFO()
    hidden.dwFlags |= subprocess.STARTF_USESHOWWINDOW
    hidden.wShowWindow = subprocess.SW_HIDE
    log_path = directory / "process.log" if os.getenv("M5_DEBUG") else Path(os.devnull)
    with log_path.open("ab") as log:
        start = time.perf_counter()
        proc = subprocess.Popen(
            exe,
            cwd=directory,
            env=environment(directory),
            stdin=subprocess.DEVNULL,
            stdout=log,
            stderr=log,
            startupinfo=hidden,
            creationflags=subprocess.CREATE_NEW_CONSOLE,
        )
        main = psutil.Process(proc.pid)
        try:
            main.cpu_affinity([0, 1, 2, 3])
            while time.perf_counter() - start < 45:
                if proc.poll() is not None:
                    raise RuntimeError(f"{kind} startup failed: {proc.returncode}")
                try:
                    data = request(port, "/", timeout=0.025)
                except (OSError, http.client.HTTPException):
                    time.sleep(0.003)
                    continue
                elapsed = (time.perf_counter() - start) * 1000
                assert json.loads(data)["hitokoto"]
                yield main, elapsed
                if kind == "rust":
                    ctrl_c(proc)
                return
            raise RuntimeError(f"{kind} startup timeout")
        except Exception:
            if os.getenv("M5_DEBUG"):
                print(
                    log_path.read_bytes()[-800:].decode(errors="replace"),
                    file=sys.stderr,
                )
            raise
        finally:
            if proc.poll() is None:
                children = main.children(recursive=True)
                proc.kill()
                for child in children:
                    try:
                        child.kill()
                    except psutil.NoSuchProcess:
                        pass
                proc.wait(timeout=10)
                psutil.wait_procs(children, timeout=10)


def free_port():
    with socket.socket() as sock:
        sock.bind((HOST, 0))
        return sock.getsockname()[1]


def snapshot(proc):
    processes = [proc, *proc.children(recursive=True)]
    for p in processes:
        if p.name().lower() != "conhost.exe" and p.cpu_affinity() != [0, 1, 2, 3]:
            raise RuntimeError("unexpected processor affinity")
    info = [p.memory_info() for p in processes]
    return (
        sum(m.rss for m in info) / MIB,
        sum(m.private for m in info) / MIB,
        len(processes),
    )


def measure(proc, port, rate, warm, seconds, update=None):
    samples = []
    switched = False
    observed = 0
    start = time.monotonic()
    with subprocess.Popen(
        [
            WORK / "load.exe",
            "-port",
            str(port),
            "-c",
            "16",
            "-warm",
            f"{warm}s",
            "-sample",
            f"{seconds}s",
            "-rate",
            str(rate),
        ],
        stdout=subprocess.PIPE,
    ) as client:
        while client.poll() is None:
            elapsed = time.monotonic() - start
            if warm <= elapsed < warm + seconds:
                samples.append(snapshot(proc))
                if update and not switched:
                    update.bundle = NEW
                    switched = True
                if update and observed < 10:
                    item = json.loads(request(port, "/status"))["server_status"][
                        "hitokoto"
                    ]
                    if (
                        item["last_updated"]
                        == json.loads(NEW["/version.json"])["updated_at"]
                    ):
                        observed += 1
                    else:
                        observed = 0
            time.sleep(0.1)
        if client.returncode or not samples or (update and observed < 10):
            raise RuntimeError(
                f"load or update failed: {client.returncode}, {observed}"
            )
        result = json.load(client.stdout)
    rss, private, processes = zip(*samples)
    result.update(
        rss_mib=median(rss),
        private_mib=median(private),
        max_rss_mib=max(rss),
        max_private_mib=max(private),
        processes=max(processes),
        samples=len(samples),
    )
    return result


def scenario(directory, kind, mirror, fast):
    port = free_port()
    origin = f"http://{HOST}:{mirror.server_port}/"
    if kind == "rust":
        shutil.copy2(ROOT / "target/release/hitokoto-api.exe", directory / "api.exe")
    mirror.bundle = OLD
    mirror.reads = 0
    with server(kind, directory, port, origin) as (_, initial):
        assert mirror.reads >= len(OLD)
        assert (
            json.loads(request(port, "/status"))["server_status"]["hitokoto"]["total"]
            == 46
        )
    mirror.bundle = {}
    with server(kind, directory, port, origin) as (proc, recovery):
        assert (
            json.loads(request(port, "/status"))["server_status"]["hitokoto"]["total"]
            == 46
        )
        mirror.bundle = OLD
        warm, sample = (1, 2) if fast else (4, 12)
        fixed = measure(proc, port, 1000, warm, sample)
        saturated = measure(proc, port, 0, warm, sample)
        updating = measure(proc, port, 1000, 1, 8, mirror)
        assert (
            json.loads(request(port, "/status"))["server_status"]["hitokoto"]["total"]
            == 43
        )
    return {
        "kind": kind,
        "fetch_ms": initial,
        "recovery_ms": recovery,
        "fixed": fixed,
        "saturated": saturated,
        "updating": updating,
    }


def rollback(directory):
    port = free_port()
    offline = f"http://{HOST}:{free_port()}/"
    exe = directory / "api.exe"
    shutil.copy2(ROOT / "target/release/hitokoto-api.exe", exe)
    assert list(directory.iterdir()) == [exe]
    source = shutil.copytree(BUNDLES / "v1.0.1", directory / "source-bundle")
    with server("rust", directory, port, offline, source) as (proc, _):
        children = [p.name() for p in proc.children(recursive=True)]
        assert all(name.lower() == "conhost.exe" for name in children), children
        assert json.loads(request(port, "/ping"))["status"] == 200
        texts = {row["hitokoto"] for row in json.loads(NEW["/sentences/k.json"])}
        assert request(port, "/?c=k&encode=text", COUNT_HOST).decode() in texts
        for _ in range(29):
            assert json.loads(request(port, "/", COUNT_HOST))["hitokoto"]
        assert (
            json.loads(request(port, "/status"))["server_status"]["hitokoto"]["total"]
            == 43
        )
    subprocess.run(
        [exe, "--export-requests"],
        env=environment(directory),
        cwd=directory,
        check=True,
    )
    pointer = directory / "sentences/current"
    old = pointer.read_bytes()
    totals = json.loads((directory / "requests.json").read_text())
    assert totals["hosts"][COUNT_HOST] == 30 and totals["all"] >= 33
    # Neither the import source nor a working HTTP mirror is available to v2.
    source.rename(directory / "detached-bundle")
    with server("node", directory, port, offline) as (_, elapsed):
        assert json.loads(request(port, "/ping"))["status"] == 200
        for _ in range(5):
            assert json.loads(request(port, "/", COUNT_HOST))["hitokoto"]
        for _ in range(60):
            status = json.loads(request(port, "/status"))
            summary = status["requests"]
            count = summary["all"]["total"]
            host = summary["hosts"].get(COUNT_HOST, {}).get("total", 0)
            if count >= totals["all"] + 7 and host == 35:
                break
            time.sleep(0.2)
        assert count >= totals["all"] + 7 and host == 35
        assert status["server_status"]["hitokoto"]["total"] == 43
        assert pointer.read_bytes() == old
        return {
            "export": totals["all"],
            "export_host": 30,
            "v2": count,
            "v2_host": host,
            "snapshot": json.loads(old)["dir"],
            "recovery_ms": elapsed,
        }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--quick", action="store_true")
    parser.add_argument("--rollback-only", action="store_true")
    parser.add_argument("--scratch", required=True, type=Path)
    args = parser.parse_args()
    if not __debug__:
        raise RuntimeError("benchmark requires Python assertions")
    # Keep the mirror, driver and client off the server's logical CPUs.
    psutil.Process().cpu_affinity(list(range(8, 16)))
    with TemporaryDirectory(dir=args.scratch) as directory:
        print(json.dumps({"rollback": rollback(Path(directory))}), flush=True)
    if args.rollback_only:
        return
    with ThreadingHTTPServer((HOST, 0), Mirror) as mirror:
        threading.Thread(target=mirror.serve_forever, daemon=True).start()
        kinds = ["node", "bun", "rust"]
        for round_id in range(1 if args.quick else 3):
            for kind in kinds[round_id:] + kinds[:round_id]:
                with TemporaryDirectory(dir=args.scratch) as directory:
                    row = scenario(Path(directory), kind, mirror, args.quick)
                    print(json.dumps(dict(round=round_id + 1, **row)), flush=True)
        mirror.shutdown()


if __name__ == "__main__":
    main()
