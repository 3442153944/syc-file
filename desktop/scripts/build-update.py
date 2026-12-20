"""构建 Slint 安装包。"""
import argparse
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
RELEASE = ROOT / "target" / "release"
INSTALLER = ROOT / "installer"
NAME = "filesync-native"
TARGETS = {
    ("windows", "x86_64"): ("nsis", "x64-setup.exe"),
    ("linux", "x86_64"): ("deb", "amd64.deb"),
    ("linux", "aarch64"): ("deb", "arm64.deb"),
}


def run(*args, check=True, **options):
    return subprocess.run(args, cwd=ROOT, check=check, **options)


def find_tool(name):
    # 已打开的终端不会自动刷新 WinGet 安装后新增的 PATH。
    found = shutil.which(name)
    if found:
        return found
    if os.name == "nt":
        locations = {
            "makensis": [
                ("ProgramFiles(x86)", "NSIS/makensis.exe"),
                ("ProgramFiles", "NSIS/makensis.exe"),
                ("LOCALAPPDATA", "tauri/NSIS/makensis.exe"),
            ],
        }
        for variable, relative in locations.get(name, []):
            root = os.environ.get(variable)
            if root and (Path(root) / relative).is_file():
                return str(Path(root) / relative)
    raise ValueError(f"未找到 {name}，请安装并加入 PATH 后重新打包")


def version(text):
    if not re.fullmatch(r"(?:0|[1-9][0-9]{0,4})(?:\.(?:0|[1-9][0-9]?)){2}", text):
        raise ValueError("版本应为 x.y.z，次版本、补丁号不能超过 99")
    if int(text.split(".")[0]) > 65535:
        raise ValueError("主版本不能超过 65535")
    return text


def make_deb(client, dest, arch, ver):
    with tempfile.TemporaryDirectory(prefix="deb-", dir=dest.parent) as tmp:
        package = Path(tmp)
        cpu = {"x86_64": "amd64", "aarch64": "arm64"}[arch]
        for src, rel in [
            (client, "usr/bin/filesync-native"),
            (RELEASE / "syc", "usr/bin/syc"),
            (INSTALLER / "filesync-native.desktop", "usr/share/applications/filesync-native.desktop"),
            (ROOT / "ui/assets/cloud.png", "usr/share/icons/hicolor/256x256/apps/filesync-native.png"),
        ]:
            target = package / rel
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(src, target)
            target.chmod(0o755 if rel.startswith("usr/bin/") else 0o644)
        control = package / "DEBIAN/control"
        control.parent.mkdir()
        control.write_text(
            f"Package: {NAME}\nVersion: {ver}\nArchitecture: {cpu}\n"
            "Section: net\nPriority: optional\nMaintainer: FileSync\n"
            "Depends: libc6 (>= 2.35), libgcc-s1, libx11-6, libxkbcommon0, libwayland-client0, "
            "libvulkan1, libfontconfig1, libdbus-1-3\n"
            "Recommends: xdg-desktop-portal, mesa-vulkan-drivers, wireguard-tools, iproute2\n"
            "Description: Private cloud desktop client (Slint)\n",
            encoding="utf-8",
        )
        package.chmod(0o755)
        run("dpkg-deb", "--root-owner-group", "--build", package, dest)


def make_exe(client, dest, arch, ver):
    nsis = find_tool("makensis")
    app_id = (INSTALLER / "app-id.txt").read_text(encoding="utf-8").strip()
    run(nsis, "/INPUTCHARSET", "UTF8", f"/DCLIENT={client}", f"/DOUTPUT={dest}",
        f"/DCLI={RELEASE / 'syc.exe'}", f"/DARCH={arch}", f"/DVERSION={ver}",
        f"/DAPP_ID={app_id}", INSTALLER / "windows.nsi")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", type=version)
    args = parser.parse_args()
    os_name = platform.system().lower()
    machine = platform.machine().lower()
    arch = {"amd64": "x86_64", "arm64": "aarch64"}.get(machine, machine)
    if (os_name, arch) not in TARGETS:
        parser.error("当前只支持 Windows x64 与 Linux amd64 / arm64 原生打包")
    cargo = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    ver = args.version or version(os.environ.get("FILESYNC_DESKTOP_VERSION") or
                                  re.search(r'^version\s*=\s*"([^"]+)"', cargo, re.M)[1])
    find_tool("makensis" if os_name == "windows" else "dpkg-deb")
    os.environ["FILESYNC_DESKTOP_VERSION"] = ver
    kind, suffix = TARGETS[(os_name, arch)]
    output = RELEASE / "bundle" / kind
    output.mkdir(parents=True, exist_ok=True)
    run("cargo", "build", "--locked", "--release", "--target-dir", ROOT / "target", "--bin", NAME)
    run("cargo", "build", "--locked", "--release", "--target-dir", ROOT / "target",
        "--manifest-path", ROOT.parent / "filesync-cli/Cargo.toml", "--bin", "syc")
    client = RELEASE / (NAME + (".exe" if os_name == "windows" else ""))
    dest = output / f"{NAME}_{ver}_{suffix}"
    with tempfile.TemporaryDirectory(prefix="package-", dir=output) as tmp:
        package = Path(tmp) / dest.name
        (make_exe if os_name == "windows" else make_deb)(client, package, arch, ver)
        # 清理旧版本遗留的旁置签名，当前构建不使用发布签名。
        dest.with_name(dest.name + ".sig").unlink(missing_ok=True)
        package.replace(dest)
    print(dest)


if __name__ == "__main__":
    try:
        main()
    except (KeyError, OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"构建失败：{error}")
