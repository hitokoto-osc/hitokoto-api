"""Linux pseudo-terminal smoke tests. No live upstream or interactive TTY."""
import fcntl
import json
import os
import pathlib
import pty
import re
import select
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import time


def run(directory, *, cols=88, rows=18, reply=None, piped=False,
        queued=False, filtered=False, interrupt=False, **env):
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
    before = termios.tcgetattr(slave)
    if queued:
        os.write(master, b"unfinished")

    def foreground():
        os.setsid()
        fcntl.ioctl(2, termios.TIOCSCTTY, 0)

    settings = {
        "HITOKOTO_DATA_DIR": directory,
        "HITOKOTO_NO_UPDATE_CHECK": "1",
        "HITOKOTO_SENTRY__ENABLED": "false",
        "HITOKOTO_SENTENCES__LOCAL_DIR": "tests/fixtures/bundle/v1.0.1",
        "HITOKOTO_SERVER__HOSTS": "127.0.0.1",
        "HITOKOTO_SERVER__PORT": "0",
        "HITOKOTO_WORKERS": "2",
        "LANG": "C.UTF-8",
        "TERM": "xterm-256color",
        **env,
    }
    data = b""
    with subprocess.Popen(
        [sys.argv[1]],
        env=settings,
        preexec_fn=foreground,
        stdin=subprocess.PIPE if piped else slave,
        stderr=slave,
        stdout=subprocess.PIPE,
    ) as child:
        try:
            deadline = time.monotonic() + 10
            answered = False
            while time.monotonic() < deadline:
                if child.poll() is not None:
                    raise AssertionError(repr(data[:300]))
                if not select.select([master], [], [], 0.15)[0]:
                    if b"HTTP ready" in data or (filtered and b"snapshot ready" in data):
                        break
                    continue
                data += os.read(master, 16384)
                if interrupt and b"\x1b[c" in data:
                    os.write(master, b"\x03")
                    assert child.wait(timeout=10) == 0
                    assert termios.tcgetattr(slave) == before
                    return data
                if not answered and b"\x1b[c" in data and reply:
                    query = re.search(rb"_Gi=(\d+),s=1,v=1,a=q", data)
                    assert query
                    os.write(master, reply.replace(b"ID", query[1]))
                    answered = True
            assert not interrupt
            assert (b"HTTP ready" in data) != filtered
            assert termios.tcgetattr(slave) == before
            if queued:
                os.write(master, b"\n")
                pending = b""
                while not pending.endswith(b"\n"):
                    assert select.select([slave], [], [], 1)[0]
                    chunk = os.read(slave, 32)
                    assert chunk
                    pending += chunk
                assert pending == b"unfinished\n", repr(pending)
            if reply:
                assert answered
            child.send_signal(signal.SIGINT)
            assert child.wait(timeout=10) == 0
            assert not child.stdout.read()
        finally:
            if child.poll() is None:
                child.kill()
            os.close(master)
            os.close(slave)
    return data


def check(directory):
    plain = run(directory, HITOKOTO_BANNER="plain")
    assert b"unknown (recovered)" not in plain
    text = plain[plain.index(b"hitokoto-api v"):]
    assert b"\x1b" not in text
    assert b"2 Tokio worker threads" in text
    assert b"SHA-256 OK" in text and b"1.0.1401" in text
    assert b"Rust / Axum" not in text
    assert re.search(rb"127\.0\.0\.1:[1-9]\d+/ping", text)
    assert b"Next sync" in text and b"Asia/Shanghai" in text

    narrow = run(directory, cols=32)
    assert b"unknown (recovered)" in narrow and b"Last sync" in narrow
    assert b"a=q" not in narrow
    for extra in ({"CI": "1"}, {"HITOKOTO_BANNER": "off"}, {"cols": 23}):
        assert b"hitokoto-api v" not in run(directory, **extra)
    structured = run(directory, HITOKOTO_JSON_LOGGING="true")
    assert all(json.loads(line)["level"] == "INFO" for line in structured.splitlines() if line)
    assert b"hitokoto-api v" not in structured
    assert b"a=q" not in run(directory, piped=True)
    assert b"a=q" not in run(directory, queued=True)
    assert b"hitokoto-api v" not in run(directory, filtered=True, RUST_LOG="hitokoto_api::snapshot=info")
    run(directory, interrupt=True)
    assert b"a=q" not in run(directory, SSH_TTY="/dev/pts/1")
    assert b"a=q" not in run(directory, NO_COLOR="1")

    passive = run(directory, piped=True, TERM="xterm-kitty", KITTY_WINDOW_ID="2")
    assert b"a=q" not in passive and passive.count(b"a=T") == 1
    inline = run(directory, TERM_PROGRAM="iTerm.app", ITERM_SESSION_ID="s")
    assert inline.count(b"1337;File=") == 1 and b"a=q" not in inline
    active = run(directory, reply=b"\x1b_Gi=ID;OK\x1b\\\x1b[?1;4c")
    assert active.count(b"a=T") == 1 and b"1337;File=" not in active
    sixel = run(directory, TERM="foot", reply=b"\x1b[6;18;9t\x1b[?1;4c")
    assert b"128;128#" in sixel and b"a=T" not in sixel
    for data in (active, inline, sixel):
        assert data.count(b"\x1b7\x1b[8A") == data.count(b"\x1b8") == 1
    timeout = run(directory)
    assert timeout.count(b"a=q") == 1
    assert b"a=T" not in timeout and b";5;93" in timeout


if __name__ == "__main__":
    assert pathlib.Path(sys.argv[1]).is_file()
    with tempfile.TemporaryDirectory() as directory:
        check(directory)
    print("startup banner PTY smoke passed")
