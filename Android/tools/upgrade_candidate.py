"""在专用 AVD 上从本地提供签名升级包，检查真实下载和覆盖安装。"""
import http.server
import json
import pathlib
import shutil
import subprocess
import sys
import threading
import urllib.parse

import blake3

PACKAGE = "com.sunyuanling.filesync.runtime.meshtest"
PORT = 19439


def main():
    adb, serial, filename, version, mode = sys.argv[1:]
    assert mode in ("optional", "mandatory")
    apk = pathlib.Path(filename)
    code = int(version)
    mandatory = mode == "mandatory"

    def device(*cmd):
        return subprocess.check_output(
            [adb, "-s", serial, *cmd], timeout=200, encoding="utf8", errors="replace"
        ).strip()

    def installed():
        line = device("shell", "dumpsys package " + PACKAGE + " | grep versionCode=")
        return int(line.split("versionCode=")[1].split()[0])

    assert device("emu", "avd", "name").splitlines()[0] == "PLQ110_API_36"
    assert f"tcp:{PORT}" not in device("reverse", "--list")
    previous = installed()
    assert code > previous
    digest = blake3.blake3().update_mmap(apk).hexdigest()
    release = dict(platform="android", version_code=code, version_name=str(code),
                   file_path="fixture", file_name="test.apk", file_size=apk.stat().st_size,
                   file_hash=digest, mandatory=mandatory, enabled=True)
    checks, downloads = [], []

    class Fixture(http.server.BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_GET(self):
            url = urllib.parse.urlsplit(self.path)
            if url.path.endswith("/update/check"):
                checks.append(urllib.parse.parse_qs(url.query)["version_code"][0])
                body = json.dumps(dict(code=200, message="ok", data=dict(
                    has_update=True, mandatory=mandatory, release=release))).encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)
            elif url.path.endswith("/file/download"):
                downloads.append(1)
                self.send_response(200)
                self.send_header("Content-Type", "application/vnd.android.package-archive")
                self.send_header("Content-Length", str(apk.stat().st_size))
                self.end_headers()
                with apk.open("rb") as src:
                    shutil.copyfileobj(src, self.wfile)
            else:
                self.send_error(404)

    with http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Fixture) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        device("reverse", f"tcp:{PORT}", f"tcp:{PORT}")
        try:
            output = device("shell", "am", "instrument", "-w", "-e", "class",
                            "com.sunyuanling.filesync.UpgradeCandidateTest", "-e", "candidate",
                            str(code), "-e", "required", str(mandatory).lower(),
                            PACKAGE + ".test/androidx.test.runner.AndroidJUnitRunner")
            print(mode, previous, code, checks, len(downloads), output[:1100], flush=True)
            assert "OK (1 test)" in output and checks and all(int(v) == previous for v in checks)
            assert len(downloads) == 1
            # 仅将已经由应用验证的同包升级文件交给包管理器，保留数据，禁止降级。
            path = f"/data/user/0/{PACKAGE}/cache/update/app_{code}.apk"
            result = device("shell", f"su 0 sh -c 'pm install -r -S {apk.stat().st_size} < {path}'")
            print(result, installed(), flush=True)
            assert "Success" in result and installed() == code
        finally:
            device("reverse", "--remove", f"tcp:{PORT}")
            server.shutdown()


if __name__ == "__main__":
    main()
