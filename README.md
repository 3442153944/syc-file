# 🗂️ 云梯 (FileSync) — 私有云文件同步、传输与组网系统

自托管的多端文件同步 / 传输平台：Go 后端 + 共享 Rust 核心，提供原生桌面端、Web / 旧版 Tauri、Android、HarmonyOS 客户端，以及组网 CLI 和服务器控制台。

## 架构

```text
┌──────────────────────────────┐
│ 原生桌面端 desktop/           │  Rust + Slint，直接链接 sys_core
├──────────────────────────────┤
│ Web / 旧版桌面端 web-view/    │  Vue 3 + Tauri 2，复用 sys_core::client_core
├──────────────────────────────┤
│ Android Android/              │  Kotlin + Compose + Rust JNI（sync_core_jni）
├──────────────────────────────┤
│ HarmonyOS harmony/            │  ArkTS + ArkUI + Rust NAPI（libfilecore.so）
└──────────────┬───────────────┘
               │ HTTP /v1（Token + Device-Id）+ WebSocket + WireGuard 覆盖网
               ▼
       ┌───────────────────────┐
       │  new_server/ (Go)      │  API · 同步引擎 · WS · 管理 · 监控 · 更新 · 组网协调
       │  cgo → sys_core        │  MySQL · Redis · 本地磁盘 allowed_paths
       └───────────────────────┘
               ▲
               │ 组网 API / 本机 IPC
       ┌───────┴────────┬──────────────┐
       │ filesync-cli/  │ server_ui/    │
       │ syc + mesh-proxy│ Qt6 控制台   │
       └────────────────┴──────────────┘
```

共享 Rust 内核 `sys_core/` 负责文件操作、blake3 / Merkle、上传规划与执行、客户端 API、mesh plan、表格核心；各端宿主负责界面、网络、认证、配置与生命周期。`desktop/` 是当前原生桌面端；`web-view/` 保留 Web 前端与旧版 Tauri 桌面端。详细模块边界见 [ARCHITECTURE.md](ARCHITECTURE.md)。

### 目录

| 目录 | 内容 |
| :--- | :--- |
| `new_server/` | Go 后端（API、同步引擎、WS、监控、更新、组网、部署模板、`SYNC_PROTOCOL.md`） |
| `sys_core/` | 共享 Rust 内核（`file_core`、`net_core` 上传、`client_core`、mesh plan、`yl_table_core`） |
| `desktop/` | 原生桌面端（Rust + Slint，安装包与更新脚本；见 [desktop/README.md](desktop/README.md)） |
| `web-view/` | Web 前端与旧版 Tauri 2 桌面端（Vue 3 / TypeScript / Vite / Naive UI / Pinia） |
| `Android/` | Android 客户端、`sync_core_jni/` Rust JNI 与 `libfilesyncd.so` 后台看护；见 [Android/SYNC_SERVICE.md](Android/SYNC_SERVICE.md) |
| `harmony/` | HarmonyOS NEXT 客户端（ArkTS + ArkUI + Rust NAPI）；见 [harmony/README.md](harmony/README.md) |
| `filesync-cli/` | `syc` 组网命令行与 `mesh-proxy/` 混合代理；见 [filesync-cli/README.md](filesync-cli/README.md) |
| `server_ui/` | 私有云服务器设置（C++ / Qt6 独立托盘控制台）；见 [server_ui/README.md](server_ui/README.md) |
| `server/`、`web/`、`windows/`、`rootinstaller/`、`file/`、`assets/` | 早期实现 / 辅助目录 / 静态资源；现行后端为 `new_server/` |

## 依赖

| 模块 | 依赖 |
| :--- | :--- |
| 后端 `new_server/` | Go `1.25.3`、C 编译器 / cgo、已构建的 `sys_core` 静态库；MySQL `8.0`、Redis `8.x` |
| 共享内核 `sys_core/` | Rust 工具链（最低 `1.74`）；后端使用静态库，Android / HarmonyOS 需对应 NDK 与交叉编译 target |
| 原生桌面端 `desktop/` | Rust（edition 2024）、MSVC / Windows SDK 或 Linux 工具链；打包需 Python 3.10+（Windows 另需 NSIS 3，Linux 需 dpkg） |
| Web / 旧版桌面端 `web-view/` | Node.js + npm；旧版 Tauri 宿主另需 Rust 与 Tauri 2 依赖 |
| Android `Android/` | JDK 21、Android SDK（compileSdk 37）、Android NDK、Rust、cargo-ndk（原生库构建） |
| HarmonyOS `harmony/` | DevEco Studio / HarmonyOS SDK、Rust、OHOS 交叉编译 targets |
| CLI `filesync-cli/` | Rust / Cargo |
| 控制台 `server_ui/` | Qt 6.9+、CMake 3.21+、Ninja；Windows 使用 MinGW 64 位；Linux 使用 g++ / Qt6 开发包 |

## 启动与构建

### 后端（Go）

```bash
# 按 new_server/config/config.example.yaml 准备 new_server/config/config.yaml
# 配置 MySQL、Redis、allowed_paths 等
cd new_server
./build.sh          # Linux：先构建 sys_core 静态库，再编译 syc-file
./run.sh            # Linux 开发启动（go run ./cmd/dev）
./deploy.sh         # Linux 部署：构建、替换、重启服务与健康检查
```

Windows 下使用 VS Code 的 Go 构建 / 调试配置，或先构建 `sys_core`（`sys_core\build.ps1`）再编译 `new_server`。部署模板与 Docker 说明在 `new_server/`。

### 共享内核（Rust）

```bash
cargo test --manifest-path sys_core/Cargo.toml --features upload --offline
# 静态库：Linux 用 sys_core/build.sh，Windows 用 sys_core/build.ps1
```

### 原生桌面端

```powershell
cd desktop
cargo test --locked
cargo build --locked
python scripts/build-update.py
```

Windows Debug / Release 需要管理员权限；高完整性目录需从已提权终端构建。详见 [desktop/README.md](desktop/README.md)。

### Web / 旧版 Tauri 桌面端

```bash
cd web-view
npm run dev
npm run build
npm run tauri -- build
```

脚本与目录说明见 [web-view/README.md](web-view/README.md)。

### Android

用 Android Studio 打开 `Android/` 构建并运行；命令行构建原生库 / 本地包可使用 `Android/build.ps1` 或 `Android/gradle-local.ps1`。Rust JNI 在 `Android/sync_core_jni/`。

### HarmonyOS

用 DevEco Studio 打开 `harmony/`；Rust 原生核心构建：

```powershell
./harmony/products/sunyuanling/build.ps1
```

### CLI

```bash
cd filesync-cli
cargo build --release
```

### 服务器控制台

```powershell
# Windows（MinGW + Qt6）
./server_ui/build-win.ps1
```

```bash
# Linux（系统 Qt6）
cd server_ui
./build-linux.sh
```

## 文档

- [ARCHITECTURE.md](ARCHITECTURE.md)：模块边界、数据流、后台与组网架构
- [new_server/SYNC_PROTOCOL.md](new_server/SYNC_PROTOCOL.md)：同步 WS / REST 契约
- [sys_core/README.md](sys_core/README.md)：共享 Rust 内核
- [desktop/README.md](desktop/README.md)：原生桌面端
- [web-view/README.md](web-view/README.md)：Web 与旧版 Tauri 桌面端
- [Android/SYNC_SERVICE.md](Android/SYNC_SERVICE.md)：Android 同步与后台服务
- [harmony/README.md](harmony/README.md)：HarmonyOS 客户端
- [filesync-cli/README.md](filesync-cli/README.md)、[filesync-cli/MESH_PROXY.md](filesync-cli/MESH_PROXY.md)：CLI 与组网代理
- [server_ui/README.md](server_ui/README.md)、[new_server/GUI.md](new_server/GUI.md)：服务器控制台
