"""The backup check against made-up backups. Linux only. Run: python3 .github/hetzner/test_backup_check.py"""

import json
import os
import subprocess
import tempfile
import threading
import time
import unittest
from datetime import datetime, timedelta, timezone
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

SCRIPT = Path(__file__).with_name("backup-check.sh")
DB = "hqc1ofbam3x5kyxjexwj1oio"


class Check(unittest.TestCase):
    def setUp(self):
        self.dir = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.dumps = self.dir / "dumps"
        self.dumps.mkdir()
        self.events, self.pings, self.refuse, self.refusal = [], 0, set(), 400
        test = self

        class Handler(BaseHTTPRequestHandler):
            def do_POST(self):
                body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
                kind = "event" if self.path == "/api/7/store/" else "ping" if self.path == "/ping" else "?"
                self.send_response(test.refusal if kind in test.refuse or kind == "?" else 200)
                self.end_headers()
                if kind == "event" and kind not in test.refuse:
                    test.events.append((json.loads(body), self.headers["X-Sentry-Auth"]))
                if kind == "ping" and kind not in test.refuse:
                    test.pings += 1

            def log_message(self, *_):
                pass

        server = HTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        port = server.server_port
        (self.dir / "env").write_text(f"GLITCHTIP_DSN=http://made0up0key@127.0.0.1:{port}/7\nHEARTBEAT_URL=http://127.0.0.1:{port}/ping\n")

    def check(self, wal="2", base_days=3, running=True):
        """One run; answers (exit code, kinds of problems)."""
        base = (datetime.now(timezone.utc) - timedelta(days=base_days)).strftime("%Y-%m-%dT%H:%M:%SZ") if base_days is not None else ""
        docker = self.dir / "docker"
        docker.write_text(f"""#!/bin/sh
case "$*" in
  ps*) {f"echo {DB}-1" if running else ":"} ;;
  *pg_stat_archiver*) [ "$2" = {DB}-1 ] && echo '{wal}' ;;
  *backup-list*) [ "$4" = {DB}-1 ] && printf 'backup_name modified\\nbase_1 2026-01-01T01:00:00Z x\\nbase_2 {base} x\\n' | grep -E '{base or "nothing"}' ;;
esac
""")
        docker.chmod(0o755)
        self.events.clear()
        self.pings = 0
        env = os.environ | {"PATH": f"{self.dir}:{os.environ['PATH']}", "BACKUP_CHECK_DIR": str(self.dir), "DUMPS": str(self.dumps), "RETRIES": "0"}
        code = subprocess.run(["bash", SCRIPT], env=env, timeout=60).returncode
        return code, [event["fingerprint"][1] for event, _ in self.events]

    def dump(self, size, hours, name="pg-dump-exponential-1.dmp"):
        path = self.dumps / name
        path.write_bytes(b"x" * size)
        os.utime(path, (time.time() - hours * 3600,) * 2)

    def good_size(self):
        return (self.dir / "last-good-size").read_text().strip()

    def test_all_well_is_a_ping_and_no_event(self):
        self.dump(1000, 2)
        self.assertEqual(self.check(), (0, []))
        self.assertEqual((self.pings, self.good_size()), (1, "1000"))

    def test_a_night_without_a_copy(self):
        self.dump(1000, 24.5)
        self.assertEqual(self.check(), (0, []), "00:30, while tonight's copy is still young")
        # What is there at 01:30 when tonight's copy never started.
        self.dump(1000, 25.47)
        self.assertEqual(self.check(), (0, ["dump-old"]))
        event, auth = self.events[0]
        self.assertIn("25 hours old", event["message"])
        self.assertIn("sentry_key=made0up0key", auth)
        self.assertEqual(self.pings, 1, "the check itself ran")

    def test_the_newest_copy_counts(self):
        self.dump(1000, 26)
        self.dump(1100, 2, "pg-dump-exponential-2.dmp")
        self.assertEqual(self.check(), (0, []))

    def test_no_copy_and_no_folder(self):
        self.assertEqual(self.check()[1], ["dump-missing"])
        self.dumps.rmdir()
        self.assertEqual(self.check()[1], ["dump-missing"])

    def test_a_small_copy_stays_a_problem(self):
        self.dump(1000, 2)
        self.check()
        self.dump(499, 2)
        self.assertEqual(self.check()[1], ["dump-small"])
        self.assertEqual(self.check()[1], ["dump-small"], "a small copy never becomes the measure")
        self.assertEqual(self.good_size(), "1000")
        self.dump(500, 2)
        self.assertEqual(self.check()[1], [])

    def test_an_empty_first_copy(self):
        self.dump(0, 2)
        self.assertEqual(self.check()[1], ["dump-small"])

    def test_the_continuous_backup_stands_still(self):
        self.dump(1000, 2)
        self.assertEqual(self.check(wal="29")[1], [])
        self.assertEqual(self.check(wal="30")[1], ["wal-stopped"])
        self.assertEqual(self.check(wal="999999")[1], ["wal-stopped"])
        self.assertEqual(self.check(base_days=8)[1], ["base-old"])

    def test_no_answer_is_a_problem(self):
        self.dump(1000, 2)
        self.assertEqual(self.check(wal="")[1], ["wal-unknown"])
        self.assertEqual(self.check(base_days=None)[1], ["base-unknown"])
        self.assertEqual(self.check(running=False)[1], ["wal-unknown", "base-unknown"])

    def test_no_ping_when_the_event_is_lost(self):
        self.refuse = {"event"}
        self.dump(1000, 30)
        self.assertEqual(self.check(), (1, []))
        self.assertEqual(self.pings, 0)

    def test_a_refused_ping_is_an_error(self):
        self.refuse = {"ping"}
        self.dump(1000, 2)
        self.assertEqual(self.check()[0], 1)

    def test_a_login_page_is_not_a_delivery(self):
        self.refusal = 302
        self.refuse = {"ping"}
        self.dump(1000, 2)
        self.assertEqual(self.check()[0], 1)
        self.refuse = {"event"}
        self.dump(1000, 30)
        self.assertEqual(self.check(), (1, []))
        self.assertEqual(self.pings, 0)

    def test_it_goes_to_the_container_when_one_is_named(self):
        with open(self.dir / "env", "a") as env:
            env.write("GLITCHTIP_CONTAINER=web-made-up\n")
        self.dump(1000, 2)
        self.assertEqual(self.check(), (1, []), "the container's address, not the one in the URL")
        self.assertEqual(self.pings, 0)


if __name__ == "__main__":
    unittest.main()
