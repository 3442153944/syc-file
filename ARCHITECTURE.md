# 云梯 (FileSync) 架构说明

> 本文只描述当前代码主线。模块细节以对应目录的 README、协议文档为准；历史设计、旧部署记录和已修复问题见 git log。

## 0. 总览

云梯是一个自托管的多端文件同步、传输与组网系统。后端为 Go 服务 `new_server/`；客户端包含原生桌面端 `desktop/`、Web / 旧版桌面端 `web-view/`、Android `Android/` 与 HarmonyOS `harmony/`；`filesync-cli/` 提供组网 CLI，`server_ui/` 提供独立的服务器托盘控制台。所有端通过 HTTP `/v1`（`Token` + `Device-Id`）、WebSocket 与设备间 WireGuard 覆盖网协作。

| 模块 | 技术 | 角色 |
|---|---|---|
| `new_server/` | Go 1.25.3 + Gin 1.12 + GORM；cgo 链接 `sys_core` | HTTP API、同步编排、WS Hub、管理 / 监控 / 更新 / 组网协调 |
| `sys_core/` | Rust（`rlib` + `staticlib`，C ABI v5） | 共享文件操作、哈希 / Merkle、上传规划与执行、客户端 API、mesh plan、表格核心 |
| `desktop/` | Rust edition 2024 + Slint 1.19.1 + Winit（软件渲染） | **当前原生桌面端**；直接链接 `sys_core`，不依赖 Node / WebView2 / Tauri |
| `web-view/` | Vue 3 + TypeScript + Vite + Naive UI + Pinia；Tauri 2 + Rust | Web 前端与旧版 Tauri 桌面端；复用 `sys_core::client_core::api` |
| `Android/` | Kotlin + Jetpack Compose + OkHttp；Rust JNI；`libfilesyncd.so` | 双向同步客户端；当前版本 `2.0.1`，支持 Root 后台看护 |
| `harmony/` | ArkTS + ArkUI（HarmonyOS NEXT，API 22）+ Rust NAPI | 仅下行同步客户端 |
| `filesync-cli/` | Rust | `syc` 组网 CLI 与 `mesh-proxy` 混合代理 |
| `server_ui/` | C++ / Qt6 | 独立的服务器设置 / 状态 / 日志托盘控制台；本机 IPC 通信 |

`new_server/sync_core/` 只是旧 C ABI 与构建入口的兼容壳，共享内核源码唯一维护在根目录 `sys_core/`。

## 1. 系统全景

```mermaid
flowchart LR
    D["原生桌面端 desktop/<br/>Rust + Slint"]
    W["Web / 旧版桌面端 web-view/<br/>Vue 3 (+ Tauri 2)"]
    A["Android<br/>Compose + OkHttp + JNI"]
    H["HarmonyOS<br/>ArkUI + NAPI"]
    S["sys_core<br/>共享 Rust 内核"]
    G["new_server (Go)<br/>API / 同步 / WS / 管理 / 组网"]
    M[("MySQL")]
    R[("Redis")]
    F[("本地磁盘 allowed_paths")]
    C["filesync-cli<br/>syc"]
    U["server_ui<br/>Qt6 控制台"]

    D --> S
    W --> S
    A --> S
    H --> S
    G -- "cgo / C ABI" --> S
    D & W & A & H -- "HTTP /v1 (Token + Device-Id) / WebSocket" --> G
    D & W & A -. "WireGuard 覆盖网：P2P / 中继" .-> G
    G --> M & R & F
    C -- "/v1/vpn/*、组网隧道" --> G
    U -- "本机 IPC / runtime.json" --> G
```

- HTTP 请求携带 `Token` 与 `Device-Id`；token 临近过期时后端用 `New-Token` 响应头续期。文件下载与部分 WS 入口使用 query 参数。
- WS 只承载事件路由与通知，不传文件字节；文件上传走分片上传协议，下载走 HTTP Range 流式。
- `sys_core` 只负责跨端共享的算法和状态机；登录、权限、界面、平台网络、配置和生命周期由各宿主负责。

## 2. 共享 Rust 内核 `sys_core/`

源码位于仓库根目录 `sys_core/`（`version 0.2.0`，Rust edition 2021，最低 Rust 1.74）。同一份核心通过不同产物复用：

- 桌面端（`desktop/` 与旧版 Tauri 宿主）直接依赖 `sys_core` 的 `client_core` / `desktop_update` 等 feature；
- Android `Android/sync_core_jni` 生成 `libsync_core_jni.so`；
- HarmonyOS `harmony/products/sunyuanling` 经 NAPI 链接 `libfilecore.so`；
- Go 后端通过 cgo 链接 `sys_core` 静态库，C ABI v5 的声明在 `sys_core/include/sys_core.h`。

核心职责：

- `file_core/`：文件预分配、句柄缓存、定位写、范围校验、整文件哈希、blake3 / Merkle、描述与 C ABI；服务端分片接收器（`receiver*`）负责 write-through 逐片落盘、位图、增量校验、finalize 与异常回退。
- `net_core/upload_planner/`：测速、链路画像、分片档位、节点选择、AIMD、重试预算与恢复调度。
- `net_core/upload/`（`upload` feature）：上传执行循环、秒传、会话重建、取消、快传收尾、节点切换；通过 `host.rs` / `bridge.rs` 把宿主 HTTP、进度与持久化接进来。
- `net_core/node_selection.rs`、`net_core/mesh.rs`：入口选择与 mesh 直连 / 中继规划。
- `client_core/`：桌面与旧版 Tauri 共用的认证、HTTP API、同步 / 传输等客户端能力。
- `yl_table_core/`：按需 feature 的表格核心（虚拟窗口、滚动、表单）；原生桌面以软件后端绘制。

边界规则：上传描述与传输期间源文件必须保持稳定；`missing=[]` 表示分片已收齐；暂停 / 取消释放 Rust Future 或桥任务；C ABI 边界 `catch_unwind`、字符串由 `fc_free_string` 释放。完整说明与测试命令见 [sys_core/README.md](sys_core/README.md)。

## 3. Go 后端 `new_server/`

后端是 Go 1.25.3 模块 `syc-file`，入口 `cmd/main.go`，由 `internal/app` 完成装配、启动与停止。主要组成：

- `internal/handler/{user,file}/`、`internal/sync/`、`internal/ws/`：用户、文件浏览 / 下载 / 上传 / 分享 / 快传、同步引擎与 worker、WebSocket Hub。
- `internal/admin/`、`internal/monitor/`、`internal/update/`、`internal/clipboard/`：管理、监控告警、版本发布与更新、剪贴板历史。
- `internal/system/`、`internal/supervisor/`、`internal/middleware/`、`internal/model/`：初始化向导、路由 / 角色、托管 frpc / ddns-go、认证 / 日志中间件、GORM 模型。
- `internal/vpn/`：WireGuard 覆盖网的地址池、ACL、设备身份、peer 对账与管理接口（见 §8）。
- `internal/localapi/`、`internal/desktopapi/`：给 `server_ui` 使用的本机管理接口（`runtime.json`、随机 token、status / restart / shutdown / config-*）。
- `config/`：`config.yaml` 读取、热字段快照、保注释编辑、原子写与配置监听；真正的配置与密码不入库。
- `pkg/`：token、password、logger、device_store、sync_store、synccore(cgo)、upload_store、volroot、procpriority 等基础设施。
- `deploy/`、`Dockerfile`、`docker/`：部署模板与开发镜像；SQL 参考集中 `sql/`。

数据：MySQL 存用户 / 设备 / 文件 / 版本 / 分享 / 同步 / 更新 / 日志等业务数据（GORM `AutoMigrate`）；Redis 存在线设备、同步队列与锁、上传会话、剪贴板短期历史；文件与版本在 `allowed_paths` / 存储根目录下，路径必须经允许根校验。

启动链大致为：配置 → 日志 → 进程优先级 → Gin 中间件 → MySQL / AutoMigrate → Redis → WS → 监控 → 临时目录 / 分享清理 → 同步 worker → 路由与静态资源 → 托管子进程与组网协调。同步契约以 [new_server/SYNC_PROTOCOL.md](new_server/SYNC_PROTOCOL.md) 为准。

## 4. 原生桌面端 `desktop/`

当前主桌面端是 `desktop/` 下的 Rust + Slint 原生程序（包名 `filesync-native`，Slint 1.19.1，Winit + 软件渲染）。Vue / Tauri 宿主只保留在 `web-view/`，不参与原生桌面端的构建与运行。

- **模块**：
  - `src/auth.rs`、`src/context.rs`：连接、认证、会话；复用 `sys_core::client_core::api`。
  - `src/menu.rs`：由服务端目录生成可见菜单与首页快捷入口，权限由后端校验。
  - `src/library/`：存储空间、文件、分享、传输与同步；传输队列保存在本次会话内。
  - `src/panels/`：监控、个人资料、系统管理；监控可定时刷新。
  - `src/table/`：将 `yl_table_core::Grid` 的可见行列与 `ui/components/data-table.slint` 对接。
  - `ui/`：`app.slint` 装配登录页 / 主工作区 / 设置弹窗；页面按功能分目录，主题与组件在 `ui/theme.slint`、`ui/components/`。
- **节点与会话**：内置主节点 / 香港 / 东京中转共享账号池，自定义节点只匹配原地址；切换节点不退出登录，后续请求使用新入口。保存的节点、设备 UUID、主题位于 Windows `%LOCALAPPDATA%\FileSyncNative`；记住的账号密码进 Windows 凭据管理器。
- **本地与更新**：
  - 打包脚本 `desktop/scripts/build-update.py` 生成 Windows NSIS / Linux deb 安装包与 `syc` CLI；版本后缀与平台必须匹配。
  - 在线更新不使用发布签名：服务端保存安装包与 BLAKE3 哈希，客户端校验大小和哈希，安装前确认发布版本未变。
  - Windows 安装器请求管理员权限，默认安装到 `Program Files\FileSyncNative`；升级等待旧客户端退出、停止当前安装目录拥有的 `WireGuardTunnel$syc0` 后替换文件；无法停止时中止，不批量结束其他 WireGuard 实例。
- **构建**：Windows Debug / Release 均在 manifest 请求管理员权限；项目目录处于高完整性时需要已提权终端。`cargo test --locked` / `cargo build --locked`；详细环境与界面目录见 [desktop/README.md](desktop/README.md)。
- **现状边界**：后台同步执行、跨重启续传与完整组网控制仍按 `desktop/README.md` 列为单独核对项，不应把旧版 Tauri 宿主具备的完整能力直接视为原生桌面端已经全部接入。

## 5. Web 与旧版桌面端 `web-view/`

`web-view/` 是 Vue 3 + TypeScript + Vite + Naive UI + Pinia 前端，同时保留 Tauri 2 宿主供旧版桌面端使用。Web 模式直接在浏览器运行；旧版 Tauri 宿主通过 Rust commands 转发网络、文件、同步、更新与组网能力，并复用 `sys_core::client_core::api`。

- 前端页面覆盖登录 / 初始化、首页概览、文件、分享、传输、同步、监控、个人资料、系统管理、应用更新与组网（Mesh）。
- Rust 模块负责节点注册 / 健康探测 / 灾备切换、传输状态、事件 WS、同步引擎 / watcher / 离线追赶 / 冲突隔离、剪贴板同步、OS 凭据管理、组网隧道与代理。
- 前端与旧 Tauri 的目录级约定见 `web-view/AGENTS.md`；原生桌面端已经迁移到 `desktop/`，这里不再作为当前桌面主线。

## 6. Android `Android/`

- 包名 `com.sunyuanling.filesync`，当前 `versionName 2.0.1`（`versionCode 20001`），`minSdk 26` / `targetSdk 37`；Kotlin + Jetpack Compose (Material3) + OkHttp + kotlinx-serialization。
- 共享核心：`Android/sync_core_jni` 依赖仓库根 `sys_core`，输出各 ABI `libsync_core_jni.so`；Kotlin `SysUpload` 仅适配 HTTP / 进度 / 会话 / 持久化事件，上传执行与重试状态机在 Rust。
- 结构：
  - `api/`：文件 / 用户 / WS / 同步 / 更新等门面；`network/`：`Request` 单例、Token 与 401 处理；`WebSocketManager` 负责事件流与断线重连。
  - `sync/SyncEngine`：任务执行（下载校验 + `.synctmp` 原子发布、删除 / 建目录、REST 回报）、递归监听与防抖、离线追赶、冲突隔离与重试。
  - `QuickShareService` / `QuickShareActivity`：快传暂存、投递与系统分享入口；`previewUtil/` 与预览页面负责在线预览。
  - `update/`：检查更新、下载复用、FileProvider 安装与强制更新。
- **标准后台**：`SyncKeepAliveService` 在 `:client_core` 进程中以 `dataSync` 前台服务运行，固定通知 ID `9002`，周期性检查网络 / 同步状态并调度 `SyncRecoveryJob`。标准模式受 Android 与 OEM 后台策略约束。
- **Root 后台看护**（`RootKeepAlive` / `SyncDaemon` / `ClientCoreProvider` / `libfilesyncd.so`）：
  - 启用后台且用户未暂停时，Kotlin 通过 `su` 启动 `libfilesyncd.so uid home groups package`；Root 初始进程 fork 两个独立子进程后退出，均脱离原应用生命周期。
  - **worker**：降到应用 UID / 组，设置 `PR_SET_NO_NEW_PRIVS`，维持 Unix socket（`worker.sock`）、Root 同步宿主、快传与状态数据库访问。每个请求记录对端 `SO_PEERCRED` PID，并检测 `:client_core` 是否存活。
  - **root supervisor**：保持 UID 0 / SELinux `u:r:ksu:s0`，只阻塞读 pipe。worker 检测到 `:client_core` 死亡且持久化计划 `active == true` 时写入指令；supervisor 执行 `/system/bin/am start-foreground-service --user <uid/100000> -n <package>/.service.SyncKeepAliveService` 拉起 `:client_core` 前台服务与通知。每次尝试间隔 5 秒；worker 退出（pipe EOF）时 supervisor 随之退出。
  - 用户从通知暂停、关闭后台或退出登录会先把 `active` / `paused` 写入持久状态，因此看护不会误拉起被用户停用的后台。
  - OPlus / ColorOS 上滑清理会杀掉主进程和 `:client_core`、移除通知，但不会杀掉 worker / supervisor；真机 Android 16 上用 `input swipe` 实测两轮，通知自动恢复耗时约 1.7 秒 / 2.1 秒，worker 与 supervisor PID 全程不变。详细实现与测试约束见 [Android/SYNC_SERVICE.md](Android/SYNC_SERVICE.md)、[Android/PROGRESS.md](Android/PROGRESS.md)。
  - 注意：标准 `dataSync` 前台服务仍受 Android 15+ 前台服务运行时长配额约束；仅 Wi-Fi 模式的网络判断与授权仍由前台服务通过 `ClientCoreProvider.checkNetwork()` 每约 3 秒续期（租约 15 秒），Root 看护的价值是在 OEM 清理后快速恢复该服务并让同步继续。

## 7. HarmonyOS `harmony/`

- HarmonyOS NEXT（API 22）ArkTS + ArkUI 工程，Rust NAPI 核心 `libfilecore.so`，仅构建 arm64-v8a / x86_64；包定位为 **download_only** 同步客户端：接收 `task_created` 与离线追赶，不上报本地变更（本地文件靠手动上传）。
- 目录：`api/`、`net/`（Range 下载、multipart、请求封装）、`download/`（并发限制、通知、持久化恢复）、`sync/`（`SyncEngine`、映射与基线）、`storage/`、`core/FileCore`（NAPI + 纯 ArkTS blake3 回退）、`service/BackgroundTaskHelper`（`DATA_TRANSFER` 长时任务）、`pages/`（四 Tab + 文件 / 传输 / 同步 / 设备 / 设置等）。
- 存储：`CloudLadderStorage` 使用 `picker.save()` + `DOWNLOAD` 授权到 `Download/<bundleName>`，文件 IO 异步；该目录授权为临时授权，退后台可能失效，后台同步先写沙盒暂存，回前台重新授权后 flush。同步基线在沙盒与公共目录 `.yt_baseline.json` 双写，`SyncBaseStore` 为权威清单；目录根哨兵 `.ytsync` 缺失时跳过 scan，避免空清单触发服务端全量重派。
- 当前不具备完整双向监听；无预览 / 搜索 / 多文件批量上传；`router.back()` 与模板残留目录的清理、上架权限说明等见 [harmony/README.md](harmony/README.md)。

## 8. 组网（WireGuard 覆盖网）

- **网络模型**：覆盖网 `172.1.0.0/16`，按 `VPNGroup` 切 /24，服务器固定 `172.1.0.254`；同组设备互通，跨组由 `VPNInterop`（`admins_only` / `full`）决定。设备地址分配持久，吊销不回收，只有删设备才释放。
- **身份与会话**：X25519 密钥；私钥只存在服务端进程内存（`hosted_keys.go`），数据库只存公钥，不落盘、不进 Redis。服务重启后设备下次取身份自动重新签发。会话由 `heartbeat`（30s）续期，过期只移出 peer，设备与地址保留。
- **数据面**：后端 `internal/vpn/reconciler.go` 管理服务器 WireGuard 接口（只加 `172.1.x/32` 路由），`kick` / `suspend` / `ban` / `release` 管理动作；STUN-lite 监听 UDP `3478`。桌面 / Android 共用 `sys_core::net_core::mesh` planner：探测期间中继承载，确认后切换直连。
- **客户端**：`filesync-cli` 的 `syc login/status/devices/groups/enroll/register/peers/wg-config/up/down/proxy` 见 CLI README；`syc proxy` 与旧版桌面端共用 `filesync-cli/mesh-proxy`，默认回环 `7897`，只转发 `172.1.0.0/16`，不修改系统代理或防火墙。旧版 Tauri 桌面端使用 `sys_core::windows_tunnel` 管理内嵌 WireGuard 1.1.1，只操作 `syc0`，私钥不经命令行或临时文件落盘。
- **详情**：接口 / 验证记录见 [filesync-cli/README.md](filesync-cli/README.md)、[filesync-cli/MESH_PROXY.md](filesync-cli/MESH_PROXY.md)；协议以 `new_server/internal/vpn/` 与 `sys_core` 代码为准。

## 9. CLI 与服务器控制台

- **`filesync-cli/`**：Rust 二进制 `syc`，不依赖 GUI / WebKit；负责登录、设备、组网登记、对端拉取、WireGuard 配置、隧道启停与混合代理。会话存 `~/.config/syc-cli/session.json`（Windows 为用户目录下 `.config/syc-cli/`），Unix 权限 600；服务端身份 / 密钥策略见 §8。见 [filesync-cli/README.md](filesync-cli/README.md)。
- **`server_ui/`**：C++/Qt6 独立控制台，对外名称「私有云服务器设置」，常驻系统托盘；读取 `config.yaml` / `log/*.log` / `runtime.json`，通过 Windows 命名管道或 Linux Unix socket 的本机 IPC（`/status`、`/restart`、`/shutdown`、`/config/*`）与 Go 后端通信，不走 TCP、不占用监听端口；单实例，同一配置只允许一个控制台。见 [server_ui/README.md](server_ui/README.md) 与 [new_server/GUI.md](new_server/GUI.md)。

## 10. 接口与数据约定

- **响应信封**：`{code,message,data}`，`code == 200` 为成功；注册等少数历史接口例外，客户端按各自接口适配。
- **标识**：每请求 `Token` + `Device-Id`；文件哈希统一 blake3；设备 ID 使用 sha256（不是文件哈希）。
- **路径安全**：所有服务端文件访问必须落在 `allowed_paths` 内；同步相对路径经 `cleanRelPath` 规范化。
- **同步工作文件**：`.synctmp` 为下载暂存；`.syncpending/` 为冲突隔离；HarmonyOS 另有 `.yt*` 记账文件，各端 watcher 忽略。
- **代码入口**：后端 `new_server/cmd/main.go`、路由 `new_server/internal/handler/routers.go`；桌面 `desktop/src/main.rs`；旧 Tauri `web-view/src-tauri/src/lib.rs`；Android `Android/app/src/main/java/com/sunyuanling/filesync/MainActivity.kt`；共享核心 `sys_core/src/lib.rs`。

## 11. 验证与已知边界

- **共享内核**：`cargo test --manifest-path sys_core/Cargo.toml --features upload --offline`；C ABI 与 mesh planner 的测试/验收见 `sys_core/README.md` 与 `sys_core/tests/`。
- **原生桌面**：`cargo test --locked`、`cargo build --locked`（Windows 高完整性目录需提权）；安装包与在线更新按 `desktop/README.md` 验证。
- **Android Root 看护**：通过真机 `adb` 验证上滑后主进程与 `:client_core` 被杀、Root worker / supervisor 存活、通知 9002 自动恢复；恢复耗时取决于轮询 / `am` 启动，实测约 1.7–2.1 秒，不能保证零消失窗口。详细测试步骤见 `Android/SYNC_SERVICE.md`。
- **HarmonyOS**：公共下载目录依赖临时授权；退后台 / 回前台行为与上架权限限制见 `harmony/README.md`。
- **模块级待办**：Android 见 `Android/PROGRESS.md`；桌面待核对项见 `desktop/README.md`；HarmonyOS 见 `harmony/README.md`；其余历史问题以代码与 git log 为准。
