# 云梯原生桌面端

Windows 版本使用 Rust 1.100.1 MSVC、Slint 1.19.1、Winit 和软件渲染。Vue 与 Tauri 宿主保留在 `../web-view`。运行 Slint 版本无需安装 WebView2、Node 或 Tauri。

## Windows 构建和启动

Windows 主程序的 Debug 和 Release 均通过 `windows.manifest` 请求管理员权限。资源管理器启动时由系统处理 UAC。若项目目录设置为高完整性，需在已提权的终端或 IDE 中编译和调试。普通权限的 Cargo 可能无法写入构建目录，直接启动要求提权的程序也可能返回系统错误 740。

在 RustRover 直接打开 `desktop/Cargo.toml`，工作目录设为 `desktop`。使用本目录的 rust-toolchain.toml 和 Visual Studio C++ 构建工具、Windows SDK。调试配置仅对 ring 和 libsqlite3-sys 禁用 C 调试信息以规避 MSVC D8050。Windows GUI 子系统对 Debug、Release 均生效。

```powershell
cargo test --locked
cargo build --locked
.\target\debug\filesync-native.exe
```

默认使用与旧端相同的主节点。登录页与主窗口右上角均可选择节点，开发时可设置环境变量 `FILESYNC_SERVER` 指向测试服务器。保存的节点、设备 UUID 和主题偏好位于 Windows 的 `%LOCALAPPDATA%\FileSyncNative`。Windows 登录页勾选「记住账号密码」后，成功登录的凭据保存在当前用户的 Windows 凭据管理器。内置中转共用账号，自定义节点只匹配原地址。主动退出登录会关闭自动登录。取消记住可删除已保存的凭据。

主节点、东京、香港是同一后端的不同中转。切换入口不退出登录，在途请求使用原地址，后续请求使用新入口。上传和下载由共享调度器选择可信线路，香港与主节点共享上游。自定义地址不自动加入内置节点池。

## 表格耗时诊断

在 RustRover 的运行配置中设置环境变量 `FILESYNC_TABLE_TIMING=1`，启动后滚动表格，在日志窗口筛选「表格」。每累计 60 个送入 Slint 模型的帧，输出一次排队、排版提交、等待回读及复制、UI 投递的平均耗时，以及从请求入队到模型更新的峰值。统计跨表格汇总，不记录单元格内容，无需打开网络 DEBUG。数据不包括 Slint 最后的窗口合成和显示器刷新，不能直接当作屏幕帧率。

## 界面目录

- `ui/app.slint` 装配登录页、主工作区和设置弹窗。
- `ui/home/` 管理导航、头像下拉与概览，`ui/auth/` 管理登录表单，`ui/settings/` 管理设置、节点和关于。
- `ui/components/` 只放跨页面复用的控件。图标位于 `ui/assets/`。Slint 和表格使用操作系统字体，Linux 运行环境需提供中文字体。
- `Theme.rpx()` 根据窗口可用宽高换算设计尺寸。系统 DPI 由 Slint 处理，表格使用同一缩放单位换算坐标。布局优先使用比例和弹性留白。

## 模块

- `src/auth.rs` 与 `src/context.rs` 负责连接、认证和会话，复用 `sys_core::client_core::api`。
- `src/menu.rs` 从服务端目录生成可见菜单和首页快捷操作。桌面菜单直接选择面板，接口权限由服务端校验。
- `src/library` 处理存储空间、文件、分享、传输与同步。传输队列保存在本次会话内。
- `src/panels` 处理监控、个人资料和系统管理等面板。监控可开启定时刷新。
- `src/table` 将 `yl_table_core::Grid` 的可见行列和偏移映射到 `ui/components/data-table.slint`。百万行测试验证虚拟窗口和末行定位。当前由 Slint 软件后端绘制，尚未接入表格的 wgpu 绘制管线。
- `ui/theme.slint` 集中管理主题色，模式可在顶栏循环切换。跟随系统使用程序启动时的系统配色。

桌面安装与发布统一使用 Slint 产物。网页沿用 `../web-view`，历史 Tauri 发布记录保留在库中，不参与版本选择。后台同步执行、跨重启续传和完整组网控制仍需单独核对。

## 原生安装包与更新

在 `desktop` 目录使用 Python 3.10 以上版本。Windows x64 需要 NSIS 3，Linux amd64 和 arm64 需要 dpkg。构建同时生成桌面程序和 `syc`。

- 本地手动安装可使用 `python scripts/build-update.py --unsigned`。未内置公钥的构建不能发布或安装在线更新。
- 正式发布使用 `python scripts/build-update.py --version 0.1.1`。稳定版本为三段数字，次版本和修订号最多两位。省略版本时使用 Cargo 包版本。
- `FILESYNC_UPDATE_PUBLIC_KEY` 为新版 minisign 两行公钥文件整体的标准 Base64。构建桌面程序和启动发布服务端时使用同一份公钥。服务端不需要私钥。
- 本机签名器使用 `FILESYNC_UPDATE_SECRET_KEY_PATH` 指向外部 minisign 私钥文件，或由 CI 的 `FILESYNC_UPDATE_SECRET_KEY` 提供完整文件的 Base64。私钥不进入仓库、安装包或服务器。不要在开启网络明文调试时发布。
- GitHub Actions 使用同名公钥变量和私钥 Secret。标签为 `desktop-v0.1.1` 等。标签构建缺少签名配置时不得发布。CI 提供构建产物，仍需管理员确认上架。

Windows 产物位于 `target/release/bundle/nsis`，Linux 位于 `target/release/bundle/deb`。安装包及同名附加 `.sig` 的签名文件必须配套。可信注释包含客户端标识、包类型、平台、架构及版本，不能通过重命名混用安装包。

管理员在“应用更新”选择平台和配套文件，指定服务端允许写入的目录，上传后核对版本、最低版本、说明及强制策略，再确认发布。相同平台、架构、包类型和版本号会替换原记录。服务端在上架前复核签名，客户端通过 HTTPS 检查、下载并验证大小、BLAKE3 和签名。安装前再次确认发布版本未变。

Windows 安装器申请管理员权限，默认安装到 `Program Files\FileSyncNative`。更新时等待旧客户端退出，停止当前安装目录拥有的 `WireGuardTunnel$syc0` 后替换文件。无法停止时中止安装。不会批量结束其他 WireGuard 实例。安装器将 `cli` 子目录添加到系统 PATH，新终端可使用 `syc --help`。卸载仅移除自有 PATH 项。Linux 包提供 `/usr/bin/filesync-native` 和 `/usr/bin/syc`，应用内更新需系统提供 pkexec。

