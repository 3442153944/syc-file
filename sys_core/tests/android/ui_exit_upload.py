"""独立上传回环服务。GET /status 检查等待状态，POST /release 允许上传继续。
不保存请求体、请求头或文件。启动后只接受固定的合成测试数据。
"""
import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlsplit

SIZE = 8 << 20
PATTERN = bytes(range(256)) * (SIZE // 256)
gate = threading.Event()
lock = threading.Lock()
state = dict(initialized=False, sessions=0, waiting=False, received=0, completed=False)
coverage = bytearray(SIZE)


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def reply(self, data, status=200):
        raw = json.dumps(data).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        try:
            self.wfile.write(raw)
        except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
            # 交接时旧连接会被主动取消。
            pass

    def do_GET(self):
        if self.path == "/status":
            with lock:
                self.reply(state.copy())
        else:
            self.reply({}, 404)

    def do_POST(self):
        url = urlsplit(self.path)
        if url.path == "/release":
            if not state["waiting"]:
                return self.reply({}, 409)
            gate.set()
            return self.reply({"released": True})
        if self.headers.get("Token") != "loopback-only" or self.headers.get("Device-Id") != "runtime-probe":
            return self.reply({}, 403)
        try:
            size = int(self.headers["Content-Length"])
            if not 0 < size <= SIZE:
                raise ValueError
            if url.path == "/v1/file/upload/chunk":
                offset = int(parse_qs(url.query)["offset"][0])
                if not state["initialized"] or offset < 0 or offset + size > SIZE:
                    raise ValueError
                state["waiting"] = True
                if not gate.wait(85):
                    return self.reply({}, 503)
                if self.rfile.read(size) != PATTERN[offset:offset + size]:
                    raise ValueError
                with lock:
                    coverage[offset:offset + size] = b"\x01" * size
                    state["received"] = coverage.count(1)
                    data = dict(length=size, received_bytes=state["received"], complete=state["received"] == SIZE)
            elif url.path == "/v1/file/upload/init":
                body = json.loads(self.rfile.read(size))
                if body["name"] != "ui-exit.bin" or body["total_size"] != SIZE:
                    raise ValueError
                # 接管时第二个执行器需重新向服务端确认缺失区间，不沿用已取消的请求。
                with lock:
                    state["initialized"] = True
                    state["sessions"] += 1
                data = dict(upload_id="ui-exit", streaming=True, total_size=SIZE, missing=[[0, SIZE]])
            elif url.path == "/v1/file/upload/complete":
                if state["received"] != SIZE or json.loads(self.rfile.read(size))["upload_id"] != "ui-exit":
                    raise ValueError
                state["completed"] = True
                data = dict(file_id=1, file_name="ui-exit.bin", storage_path="fixture", file_size=SIZE)
            else:
                return self.reply({}, 404)
        except (KeyError, ValueError, TypeError):
            return self.reply({}, 400)
        self.reply(dict(code=200, message="ok", data=data))


if __name__ == "__main__":
    ThreadingHTTPServer(("127.0.0.1", 19437), Fixture).serve_forever()
