"""在生成独立页面后执行全部 JS/WASM 回归。每个脚本有独立的模拟浏览器环境。"""
from pathlib import Path
import re
import subprocess

tests = Path(__file__).resolve().parent
module = (tests.parent / "demo/index.html").read_text(encoding="utf-8")
script = module.split('<script type="module">')[1].split("</script>")[0]
subprocess.run(["node", "--input-type=module", "--check"], input=script.encode(), check=True)
for path in sorted(tests.glob("*.mjs")):
    result = subprocess.run(["node", path.name], cwd=tests, capture_output=True)
    if result.returncode:
        # 内联脚本的报错堆栈含完整 data URL，去除编码串以便定位实际错误。
        message = (result.stdout + result.stderr).decode("utf-8", errors="replace")
        print(re.sub(r"[A-Za-z0-9+/=]{150,}", "...", message))
        raise SystemExit(result.returncode)
    print("PASS", path.name)
