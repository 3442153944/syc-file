"""Run DownloadDeviceTest against an isolated synthetic HTTP fixture on the emulator host.
Build and install the meshTest app and its AndroidTest APK first. Requires opencv-python and blake3.
"""
from collections import Counter
from hashlib import sha256
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import re
import json
import blake3
import subprocess
import sys
import tempfile
import threading
from urllib.parse import urlsplit, parse_qs

import cv2
import numpy as np

payload = bytes(range(251)) * 267373
with tempfile.TemporaryDirectory() as tmp:
    path = str(Path(tmp) / "test.mp4")
    writer = cv2.VideoWriter(path, cv2.VideoWriter_fourcc(*"mp4v"), 24, (320, 240))
    for i in range(48):
        writer.write(np.full((240, 320, 3), i * 5, dtype=np.uint8))
    writer.release()
    video = Path(path).read_bytes()

digest = blake3.blake3(payload).hexdigest()
counts = Counter()
sizes = set()
sessions = set()
lock = threading.Lock()


class Fixture(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def do_POST(self):
        assert self.path == "/v1/file/download/receipt"
        req = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert req["session_id"] in sessions
        event = req["event"]
        if event in ("verify", "completed"):
            assert req["size"] == len(payload)
            if req["hash"] != digest:
                counts["hash_mismatch"] += 1
                self.send_error(422)
                return
        counts[event] += 1
        if event == "completed" and counts[event] == 1:
            self.send_error(503)
            return
        self.reply(b'{"code":200}', mime="application/json")

    def do_GET(self):
        url = urlsplit(self.path)
        args = parse_qs(url.query)
        node = url.path.split("/v1/")[0] or "active"
        wrong = node == "/wrong"
        if url.path.endswith("/ping"):
            body = b'{"data":{"node":"other"}}' if wrong else b'{"data":{"node":"test"}}'
            return self.reply(body)
        if wrong:
            counts["mismatch"] += 1
            return self.send_error(403)
        if url.path.endswith("/speedtest/download"):
            return self.reply(bytes(int(args["bytes"][0])))
        if args.get("name") == ["video.mp4"]:
            return self.reply(video, mime="video/mp4")
        start, end = map(int, re.fullmatch(r"bytes=(\d+)-(\d+)", self.headers["Range"]).groups())
        with lock:
            sessions.add(args["session_id"][0])
            corrupt = end > 0 and not counts["corrupt"]
            if corrupt:
                counts["corrupt"] += 1
            elif end > 0:
                counts[node] += 1
                sizes.add(end - start + 1)
        part = payload[start:end+1]
        if args.get("name") == ["damaged"] and start == 0 and end > 0:
            part = bytes([part[0] ^ 1]) + part[1:]
        self.reply(part, f"bytes {start + int(corrupt)}-{end}/{len(payload)}")

    def reply(self, data, content_range=None, mime="application/octet-stream"):
        self.send_response(206 if content_range else 200)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(data)))
        if content_range:
            self.send_header("Content-Range", content_range)
            self.send_header("X-History-ID", "42")
        self.end_headers()
        try:
            self.wfile.write(data)
        except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
            self.close_connection = True


with ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    result = subprocess.run([
        "adb", "-s", sys.argv[1], "shell", "am", "instrument", "-w",
        "-e", "class", "com.sunyuanling.filesync.DownloadDeviceTest",
        "-e", "fixturePort", str(server.server_port), "-e", "sha", sha256(payload).hexdigest(),
        "com.sunyuanling.filesync.meshtest.test/androidx.test.runner.AndroidJUnitRunner"
    ], capture_output=True, text=True, timeout=100)
    server.shutdown()
    print(result.stdout, result.stderr, counts, sorted(sizes), "sessions", len(sessions))
    assert "OK (3 tests)" in result.stdout
    assert counts["corrupt"] == 1 and counts["mismatch"] == 0 and len(sessions) == 2
    assert counts["verify"] == 1 and counts["completed"] == 2
    assert counts["failed"] == 1 and counts["hash_mismatch"] == 1
    assert counts["active"] and counts["/other"] and len(sizes) > 1
