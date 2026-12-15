"""生成自包含 HTML。仅使用 Python 标准库，运行页面时不下载字体或依赖前端工程。"""
import base64
import os
from pathlib import Path
import shutil
import subprocess

demo = Path(__file__).resolve().parent
core = demo.parents[2]
output = demo.parent / "target"
pkg = output / "site" / "pkg"
target = Path(os.environ.get("CARGO_TARGET_DIR", core / "target")).resolve()
bindgen = shutil.which("wasm-bindgen") or output / "wasm-bindgen.exe"

# 仅为演示页选用已验证的工具链，不修改 sys_core 的默认 Rust 版本或原生产物类型。
toolchain = os.environ.get("YL_TABLE_TOOLCHAIN", "1.100.1")
subprocess.run([
    "cargo", "+" + toolchain, "rustc", "--release", "--locked", "--lib", "--target", "wasm32-unknown-unknown",
    "--features", "yl_table_demo", "--crate-type", "cdylib", "--target-dir", target,
], cwd=core, check=True)
subprocess.run([
    bindgen, "--target", "web", "--out-dir", pkg,
    target / "wasm32-unknown-unknown/release/sys_core.wasm",
], check=True)


def data_url(path, mime):
    return "data:" + mime + ";base64," + base64.b64encode(path.read_bytes()).decode("ascii")


# 字体已随 Rust 编入 WASM，HTML 只附带许可文本，不重复嵌入字体文件。
html = (demo / "index.html").read_text(encoding="utf-8")
for script in ("input.js", "pipeline.js", "display.js", "form.js", "layout.js", "tools.js", "details.js", "render.js", "subtables.js", "actions.js", "mirrors.js", "showcase.js"):
    source = (demo / "scripts" / script).read_bytes()
    if script == "form.js":
        validation = data_url(demo / "scripts" / "validation.js", "text/javascript")
        source = source.replace(b"./validation.js", validation.encode("ascii"))
    html = html.replace("./scripts/" + script, "data:text/javascript;base64," + base64.b64encode(source).decode("ascii"))
html = html.replace("./pkg/sys_core.js", data_url(pkg / "sys_core.js", "text/javascript"))
html = html.replace("./pkg/sys_core_bg.wasm",
                    data_url(pkg / "sys_core_bg.wasm", "application/wasm"))
license_text = "\n".join((demo.parent / "fonts" / name).read_text(encoding="utf-8")
                         for name in ("OFL.txt", "FiraMono-OFL.txt"))
page = output / "yl-table.html"
page.write_text(html + "\n<!-- 演示字体许可\n" + license_text + "\n-->\n", encoding="utf-8")
form_page = output / "yl-form.html"
form_page.write_text(page.read_text(encoding="utf-8").replace('<html lang="zh-CN">', '<html lang="zh-CN" data-form="1">'), encoding="utf-8")
layout_page = output / "yl-layout.html"
layout_page.write_text(form_page.read_text(encoding="utf-8").replace('data-form="1"', 'data-form="1" data-layout="1"', 1), encoding="utf-8")
print(page, form_page, layout_page)
