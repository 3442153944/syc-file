"""构建 Slint 客户端和安装包。签名只面向新版安装包，可信注释绑定版本与架构。"""
import argparse
import base64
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


def run(*args, **options):
    # 构建工具与安装器不需要接触签名私钥。签名器也只通过临时文件读取。
    env = {k: v for k, v in os.environ.items() if not k.startswith("FILESYNC_UPDATE_SECRET_KEY")}
    subprocess.run(args, cwd=ROOT, check=True, env=env, **options)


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
    nsis = shutil.which("makensis") or Path(os.environ["ProgramFiles(x86)"]) / "NSIS/makensis.exe"
    run(nsis, "/INPUTCHARSET", "UTF8", f"/DCLIENT={client}", f"/DOUTPUT={dest}",
        f"/DCLI={RELEASE / 'syc.exe'}", f"/DARCH={arch}", f"/DVERSION={ver}", INSTALLER / "windows.nsi")


def sign(package, os_name, arch, ver):
    kind, suffix = TARGETS[(os_name, arch)]
    if package.name != f"{NAME}_{ver}_{suffix}" or not package.is_file() or package.is_symlink():
        raise ValueError("仅接受与目标平台、架构和版本一致的新版安装包")
    trusted = f"{NAME}|slint-{kind}|{os_name}|{arch}|{ver}"
    # 在发布环境中提供独立的 minisign 密钥对，绝不读取旧客户端的签名目录。
    public = base64.b64decode(os.environ["FILESYNC_UPDATE_PUBLIC_KEY"].strip(), validate=True)
    with tempfile.TemporaryDirectory(prefix="filesync-sign-") as tmp:
        folder = Path(tmp)
        pub = folder / "release.pub"
        pub.write_bytes(public)
        if os.environ.get("FILESYNC_UPDATE_SECRET_KEY_PATH"):
            secret = Path(os.environ["FILESYNC_UPDATE_SECRET_KEY_PATH"]).resolve(strict=True)
        else:
            secret = folder / "release.key"
            raw = base64.b64decode(os.environ["FILESYNC_UPDATE_SECRET_KEY"].strip(), validate=True)
            with os.fdopen(os.open(secret, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "wb") as stream:
                stream.write(raw)
        raw_sig = folder / "artifact.minisig"
        run("minisign", "-S", "-H", "-t", trusted, "-s", secret, "-m", package, "-x", raw_sig)
        run("minisign", "-V", "-p", pub, "-m", package, "-x", raw_sig)
        if f"trusted comment: {trusted}" not in raw_sig.read_text(encoding="utf-8").splitlines():
            raise ValueError("minisign 未保留客户端版本信息")
        signature = package.with_name(package.name + ".sig")
        signature.write_bytes(base64.b64encode(raw_sig.read_bytes()))
        print(signature)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", type=version)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--unsigned", action="store_true", help="仅构建，不生成签名")
    mode.add_argument("--sign-only", type=Path, help="给 CI 跨平台构建产生的新版安装包附加签名")
    args = parser.parse_args()
    if args.sign_only:
        package = args.sign_only.absolute()
        for (os_name, arch), (_, suffix) in TARGETS.items():
            if package.name.endswith("_" + suffix):
                ver = version(package.name.removeprefix(NAME + "_").removesuffix("_" + suffix))
                if args.version and args.version != ver:
                    parser.error("指定版本与待签名包不一致")
                sign(package, os_name, arch, ver)
                return
        parser.error("无法识别安装包平台")
    os_name = platform.system().lower()
    machine = platform.machine().lower()
    arch = {"amd64": "x86_64", "arm64": "aarch64"}.get(machine, machine)
    if (os_name, arch) not in TARGETS:
        parser.error("当前只支持 Windows x64 与 Linux amd64 / arm64 原生打包")
    cargo = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    ver = args.version or version(os.environ.get("FILESYNC_DESKTOP_VERSION") or
                                  re.search(r'^version\s*=\s*"([^"]+)"', cargo, re.M)[1])
    if not args.unsigned and not (os.environ.get("FILESYNC_UPDATE_PUBLIC_KEY") and
            (os.environ.get("FILESYNC_UPDATE_SECRET_KEY_PATH") or os.environ.get("FILESYNC_UPDATE_SECRET_KEY"))):
        parser.error("未配置新版公钥和签名密钥；仅本地安装时可显式传入 --unsigned")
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
        if not args.unsigned:
            sign(package, os_name, arch, ver)
        dest.with_name(dest.name + ".sig").unlink(missing_ok=True)
        package.replace(dest)
        if not args.unsigned:
            package.with_name(package.name + ".sig").replace(dest.with_name(dest.name + ".sig"))
    print(dest)


if __name__ == "__main__":
    try:
        main()
    except (KeyError, OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"构建失败：{error}")
