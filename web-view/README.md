# web-view — Web 前端与旧版 Tauri 2 桌面端

本目录保存云梯的 Vue 3 + TypeScript 前端，以及 Tauri 2 + Rust 的旧版桌面宿主。当前原生桌面端已经迁移到 [`../desktop/README.md`](../desktop/README.md)（Rust + Slint，不需要 Node / WebView2 / Tauri）；本目录继续用于网页模式与旧版 Tauri 客户端，并为上述前端提供页面代码。

## 技术栈

- 前端：Vue 3、TypeScript、Vite、Naive UI、Pinia、Vue Router
- 桌面宿主：Tauri 2、Rust（reqwest / tokio-tungstenite / notify 等）
- 共享能力：通过 `sys_core::client_core::api` 复用 Rust 客户端核心；文件哈希、上传调度与执行等算法统一由 [`../sys_core/README.md`](../sys_core/README.md) 维护

## 目录

- `src/`：`api/`、`components/`、`composables/`、`models/`、`request/`、`router/`、`store/`、`styles/`、`utils/`、`views/` 等前端代码
- `src-tauri/`：旧版 Tauri 宿主，负责网络、节点探测与灾备、同步引擎 / watcher、WebSocket、剪贴板同步、组网隧道与代理、OS 凭据管理与更新命令
- `AGENTS.md`：本目录前端的开发约定（目录拆分、UI / 主题、表格、验证）

## 常用命令

在 `web-view/` 目录执行（脚本定义见 `package.json`）：

```bash
npm run dev        # Vite 开发服务器
npm run build      # 前端构建
npm run preview    # 预览构建结果
npm run tauri -- <tauri 参数>  # 旧版 Tauri 宿主开发 / 构建
npm run test:unit  # 前端单元测试
```

Windows 旧版桌面端、Web 前端与原生桌面端的边界和架构说明见 [`../ARCHITECTURE.md`](../ARCHITECTURE.md)。
