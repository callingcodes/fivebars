#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["jsonschema>=4.18"]
# ///

import json
import os
import signal
import subprocess
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from jsonschema import Draft202012Validator

SCHEMA = json.loads((Path(__file__).parents[3] / "spec/protocol.schema.json").read_text())
PROTOCOL = Draft202012Validator(SCHEMA)
SNAPSHOT = Draft202012Validator({"$ref": "#/$defs/Snapshot", "$defs": SCHEMA["$defs"]})


class Daemon:

    def __init__(self, *args, stdin=subprocess.PIPE):
        self.process = subprocess.Popen(
            [BINARY, *args], stdin=stdin, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True
        )
        self.lines = []
        self.changed = threading.Condition()
        self._reader = threading.Thread(target=self._collect, daemon=True)
        self._reader.start()

    def _collect(self):
        for line in self.process.stdout:
            with self.changed:
                self.lines.append(json.loads(line))
                self.changed.notify_all()

    def command(self, **command):
        PROTOCOL.validate(command)
        self.write(json.dumps(command))

    def write(self, line):
        self.process.stdin.write(line + "\n")
        self.process.stdin.flush()

    def wait_for(self, what, matches, timeout=5):
        with self.changed:
            seen = max(len(self.lines) - 1, 0)
            found = self.changed.wait_for(
                lambda: next((line for line in self.lines[seen:] if matches(line)), None), timeout
            )
        assert found, f"no line with {what} in {timeout} s, last: {self.lines[-1:]}"
        return found

    def exit_code(self, timeout=3):
        code = self.process.wait(timeout)
        self._reader.join(timeout)
        return code

    def snapshots(self):
        for line in self.lines:
            SNAPSHOT.validate(line)
            PROTOCOL.validate(line)
        return self.lines


def loopback(host):
    daemon = Daemon("--host", host, "--no-stats")
    time.sleep(3)
    daemon.process.send_signal(signal.SIGTERM)
    assert daemon.exit_code() == 0
    lines = daemon.snapshots()
    last = lines[-1]
    assert lines[0]["status"] in ("starting", "up") and last["status"] == "up", (lines[0]["status"], last)
    assert last["bars"] == 5 and last["quality_title"] == "Excellent", last
    assert last["resolved_address"] == host and 0 < last["latest_ping_ms"] < 100, last
    assert last["session"]["replied"] >= 3 and last["session"]["lost"] == 0, last["session"]
    assert len(last["chart"]["buckets"]) == 36
    assert any(bucket["tone"] == "good" for bucket in last["chart"]["buckets"])
    print(json.dumps(last, ensure_ascii=False)) if host == "127.0.0.1" else None
    return f"{len(lines)} snapshots, {lines[0]['status']} to {last['status']}, {last['latest_ping_ms']:.3f} ms, SIGTERM exits 0"


def loopback_v4():
    return loopback("127.0.0.1")


def loopback_v6():
    return loopback("::1")


def outage():
    daemon = Daemon("--host", "fivebars.invalid", "--no-stats")
    early = daemon.wait_for("a failed lookup", lambda line: line["last_error"])
    assert early["status"] == "starting" and early["down_reason"] is None, early
    down = daemon.wait_for("status down", lambda line: line["status"] == "down", timeout=15)
    assert down["title"] == "Failed" and down["down_reason"] == "host_not_found", down
    daemon.command(type="set_config", hostname="127.0.0.1")
    daemon.wait_for("a recovery", lambda line: line["status"] == "up" and line["bars"] == 5)
    daemon.command(type="quit")
    assert daemon.exit_code() == 0
    seen = list(dict.fromkeys(line["status"] for line in daemon.snapshots()))
    assert seen == ["starting", "down", "up"], seen
    return f"{down['down_reason_text']!r}, last_error {down['last_error']!r}, then up on a new host"


def commands():
    with tempfile.TemporaryDirectory() as folder:
        stats = Path(folder) / "state/stats.json"
        daemon = Daemon("--host", "127.0.0.1", "--stats-path", str(stats))
        daemon.wait_for("2 replies", lambda line: line["session"]["replied"] >= 2)
        daemon.command(
            type="set_config", ping_interval_secs=5, slow_ping_threshold_ms=250, ping_timeout_secs=2.5,
            loss_mode="always", notifications=True,
        )
        changed = daemon.wait_for("the new settings", lambda line: line["config"]["loss_mode"] == "always")
        assert changed["config"] == {
            "hostname": "127.0.0.1", "ping_interval_secs": 5, "slow_ping_threshold_ms": 250,
            "ping_timeout_secs": 2.5, "loss_mode": "always", "notifications": True,
        }, changed["config"]
        assert changed["title"].endswith(" (0%)") and changed["loss_digits"] == 1, changed["title"]
        daemon.command(type="reset_session")
        reset = daemon.wait_for("an empty session", lambda line: line["session"]["sent"] == 0)
        assert reset["all_time"]["sent"] >= 2, reset["all_time"]
        daemon.write("not a command")
        daemon.command(type="quit")
        assert daemon.exit_code() == 0
        daemon.snapshots()
        assert "ignored command" in daemon.process.stderr.read()
        saved = json.loads(stats.read_text())
        assert saved["127.0.0.1"]["sent"] == reset["all_time"]["sent"], saved
        assert os.listdir(stats.parent) == ["stats.json"]
        return f"set_config, reset_session and quit, saved {saved}"


def waybar():
    daemon = Daemon("--host", "127.0.0.1", "--no-stats", "--format", "waybar", stdin=subprocess.DEVNULL)
    up = daemon.wait_for("a full score", lambda line: line["percentage"] == 100)
    assert set(up) == {"text", "tooltip", "class", "alt", "percentage"}, up
    assert (up["class"], up["alt"]) == ("good", "up") and up["text"].endswith("ms"), up
    daemon.process.send_signal(signal.SIGINT)
    assert daemon.exit_code() == 0
    return f"{json.dumps(up)}, SIGINT exits 0"


def ui_goes_away():
    daemon = Daemon("--host", "127.0.0.1", "--no-stats")
    daemon.wait_for("a reply", lambda line: line["status"] == "up")
    daemon.process.stdin.close()
    assert daemon.exit_code() == 0
    daemon.snapshots()

    reader, writer = os.pipe()
    os.close(reader)
    orphan = subprocess.Popen(
        [BINARY, "--host", "127.0.0.1", "--no-stats"], stdin=subprocess.PIPE, stdout=writer
    )
    os.close(writer)
    assert orphan.wait(5) == 0
    return "exits 0 when stdin or stdout closes"


def ui_hangs():
    reader, writer = os.pipe()
    os.set_blocking(writer, False)
    try:
        while True:
            os.write(writer, b"x" * 512)
    except BlockingIOError:
        os.set_blocking(writer, True)
    stuck = subprocess.Popen(
        [BINARY, "--host", "127.0.0.1", "--no-stats"], stdin=subprocess.PIPE, stdout=writer
    )
    time.sleep(1.5)
    stuck.send_signal(signal.SIGTERM)
    assert stuck.wait(3) == 0
    os.close(writer)
    os.close(reader)
    return "SIGTERM exits 0 while stdout is blocked"


def main():
    scenarios = [loopback_v4, loopback_v6, outage, commands, waybar, ui_goes_away, ui_hangs]
    failures = 0
    with ThreadPoolExecutor(len(scenarios)) as pool:
        runs = [(scenario.__name__, pool.submit(scenario)) for scenario in scenarios]
        for name, run in runs:
            error = run.exception()
            failures += error is not None
            print(f"FAIL {name}: {error!r}" if error else f"ok   {name}: {run.result()}")
    return 1 if failures else 0


if __name__ == "__main__":
    BINARY = str(Path(sys.argv[1]).resolve())
    sys.exit(main())
