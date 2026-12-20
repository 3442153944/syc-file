# 云梯原生桌面端

Windows 版本使用 Rust 1.100.1 MSVC、Slint 1.19.1、Winit 和软件渲染。Vue 与 Tauri 宿主保留在 `../web-view`。运行 Slint 版本无需安装 WebView2、Node 或 Tauri。

## Windows 构建和启动

在 RustRover 直接打开 `desktop/Cargo.toml`，工作目录设为 `desktop`。使用本目录的 rust-toolchain.toml 和 Visual Studio C++ 构建工具、Windows SDK。调试配置仅对 ring 和 libsqlite3-sys 禁用 C 调试信息以规避 MSVC D8050。Windows GUI 子系统对 Debug、Release 均生效。

```powershell
cargo test --locked
cargo build --locked
.\target\debug\filesync-native.exe
```

默认使用与旧端相同的主节点。登录页与主窗口右上角均可选择节点，开发时可设置环境变量 `FILESYNC_SERVER` 指向测试服务器。保存的节点、设备 UUID 和主题偏好位于 Windows 的 `%LOCALAPPDATA%\FileSyncNative`。登录凭证仅保留在进程内。

主节点、东京、香港是同一后端的不同中转。切换入口不退出登录，在途请求使用原地址，后续请求使用新入口。上传和下载由共享调度器选择可信线路，香港与主节点共享上游。自定义地址不自动加入内置节点池。

## 界面目录

- `ui/app.slint` 装配登录页、主工作区和设置弹窗。
- `ui/home/` 管理导航、头像下拉与概览，`ui/auth/` 管理登录表单，`ui/settings/` 管理设置、节点和关于。
- `ui/components/` 只放跨页面复用的控件。图标与字体位于 `ui/assets/`、`ui/fonts/`。分发时附带 Noto Sans SC 的 OFL.txt。
- `Theme.rpx()` 根据窗口可用宽高换算设计尺寸。系统 DPI 由 Slint 处理，表格使用同一缩放单位换算坐标。布局优先使用比例和弹性留白。

## 模块

- `src/auth.rs` 与 `src/context.rs` 负责连接、认证和会话，复用 `sys_core::client_core::api`。
- `src/menu.rs` 从服务端目录生成可见菜单和首页快捷操作。桌面菜单直接选择面板，接口权限由服务端校验。
- `src/library` 处理存储空间、文件、分享、传输与同步。传输队列保存在本次会话内。
- `src/panels` 处理监控、个人资料和系统管理等面板。监控可开启定时刷新。
- `src/table` 将 `yl_table_core::Grid` 的可见行列和偏移映射到 `ui/components/data-table.slint`。百万行测试验证虚拟窗口和末行定位。当前由 Slint 软件后端绘制，尚未接入表格的 wgpu 绘制管线。
- `ui/theme.slint` 集中管理主题色，模式可在顶栏循环切换。跟随系统使用程序启动时的系统配色。

原生版本尚未完整覆盖旧端的托盘、后台同步执行、跨重启续传、媒体预览、组网隧道与版本发布流程。现有完整客户端仍可使用 `../web-view`。

