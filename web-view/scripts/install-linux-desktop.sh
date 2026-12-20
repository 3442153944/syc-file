#!/bin/bash
# 构建并安装 Slint 桌面端和 syc CLI，使用系统 apt 处理依赖。
# 用法：bash scripts/install-linux-desktop.sh [--pin] [--desktop] [--no-build] [--uninstall]
# --pin 固定到 GNOME Dock；--desktop 建立桌面快捷方式。
# --no-build 安装最近构建的本机架构原生 DEB。--uninstall 卸载原生桌面端。
# 本地安装不使用签名私钥；正式发布请使用 desktop/scripts/build-update.py。
set -euo pipefail

APP_ID=filesync-native
ROOT="$(cd "$(dirname "$0")/../../desktop" && pwd)"
DEB_DIR="$ROOT/target/release/bundle/deb"
PIN=0
DESK=0
BUILD=1
UNINSTALL=0

while [ $# -gt 0 ]; do
    case "$1" in
        --pin) PIN=1; shift ;;
        --desktop) DESK=1; shift ;;
        --no-build) BUILD=0; shift ;;
        --uninstall) UNINSTALL=1; shift ;;
        -h|--help) sed -n '2,6p' "$0"; exit 0 ;;
        *) echo "未知参数: $1（--help 查看用法）" >&2; exit 2 ;;
    esac
done

DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
DESKTOP_DIR="$(xdg-user-dir DESKTOP 2>/dev/null || echo "$HOME/Desktop")"
SYS_ENTRY="/usr/share/applications/$APP_ID.desktop"
FAV_KEY="$APP_ID.desktop"

have() { command -v "$1" >/dev/null 2>&1; }
as_root() { if [ "$(id -u)" = 0 ]; then "$@"; else sudo "$@"; fi; }
fav_get() { gsettings get org.gnome.shell favorite-apps 2>/dev/null; }

unpin() {
    have gsettings || return 0
    local cur; cur="$(fav_get)" || return 0
    case "$cur" in *"'$FAV_KEY'"*) ;; *) return 0 ;; esac
    local new; new="$(echo "$cur" | sed -e "s/, *'$FAV_KEY'//" -e "s/'$FAV_KEY', *//" -e "s/'$FAV_KEY'//")"
    gsettings set org.gnome.shell favorite-apps "$new" && echo "已从 Dock 取消固定"
}

if [ "$UNINSTALL" = 1 ]; then
    unpin || true
    rm -f "$DESKTOP_DIR/$APP_ID.desktop"

    if dpkg -s "$APP_ID" >/dev/null 2>&1; then
        as_root apt-get remove -y "$APP_ID"
    else
        echo "系统里没有安装 $APP_ID"
    fi
    echo "已卸载"
    exit 0
fi

# ── 构建 ──────────────────────────────────────────────────────
if [ "$BUILD" = 1 ]; then
    python3 "$ROOT/scripts/build-update.py" --unsigned
fi

DEB="$(ls -t "$DEB_DIR"/${APP_ID}_*_"$(dpkg --print-architecture)".deb 2>/dev/null | head -1 || true)"
if [ -z "$DEB" ]; then
    echo "找不到 deb：$DEB_DIR/${APP_ID}_*.deb（去掉 --no-build 重新构建）" >&2
    exit 1
fi
DEB="$(readlink -f "$DEB")"
echo "==> 安装 $DEB"

# ── 安装 ──────────────────────────────────────────────────────

as_root apt-get install -y --reinstall "$DEB"

[ -f "$SYS_ENTRY" ] || { echo "安装后没有找到 $SYS_ENTRY，请检查 deb" >&2; exit 1; }
echo "==> 已安装：$(dpkg-query -W -f='${Package} ${Version}' "$APP_ID")"
echo "    可执行文件：$(command -v "$APP_ID" || echo /usr/bin/$APP_ID)"
echo "    应用入口：  $SYS_ENTRY"

if pgrep -x "$APP_ID" >/dev/null 2>&1; then
    echo "注意：检测到云梯正在运行，它还是旧版本；退出后重新打开才会用上新安装的版本。"
fi

# ── 桌面快捷方式 ──────────────────────────────────────────────
if [ "$DESK" = 1 ]; then
    if [ -d "$DESKTOP_DIR" ]; then
        cp -f "$SYS_ENTRY" "$DESKTOP_DIR/$APP_ID.desktop"
        chmod +x "$DESKTOP_DIR/$APP_ID.desktop"
        # GNOME 需要标记为「可信」，否则桌面上的快捷方式是灰的、双击不会启动
        have gio && gio set "$DESKTOP_DIR/$APP_ID.desktop" metadata::trusted true 2>/dev/null || true
        echo "==> 已在桌面创建快捷方式：$DESKTOP_DIR/$APP_ID.desktop（若图标是灰色：右键 → 允许启动）"
    else
        echo "没有找到桌面目录 $DESKTOP_DIR，已跳过桌面快捷方式" >&2
    fi
fi

# ── 固定到 Dock ───────────────────────────────────────────────
if [ "$PIN" = 1 ]; then
    if have gsettings && cur="$(fav_get)"; then
        case "$cur" in
            *"'$FAV_KEY'"*) echo "==> Dock 里已经固定过了" ;;
            "@as []"|"[]") gsettings set org.gnome.shell favorite-apps "['$FAV_KEY']" && echo "==> 已固定到 Dock" ;;
            *) gsettings set org.gnome.shell favorite-apps "${cur%]}, '$FAV_KEY']" && echo "==> 已固定到 Dock" ;;
        esac
    else
        echo "无法写入 Dock 收藏（没有 gsettings，或不在桌面会话里，比如通过 ssh 运行，或用了 sudo 跑整个脚本）。" >&2
        echo "请在桌面的终端里运行：bash scripts/install-linux-desktop.sh --no-build --pin" >&2
        echo "或者：启动应用后在 Dock 图标上右键 → 添加到收藏夹。" >&2
    fi
fi

echo
echo "完成。在「显示应用程序」里搜「云梯」即可启动。"
