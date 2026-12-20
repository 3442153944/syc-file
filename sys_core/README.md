# sys_core：FileSync 共享操作内核

共享文件和上传内核只在本目录维护。桌面直接链接 rlib，Android 的 JNI 包装链接同一 crate，Go 直接链接本目录的 staticlib。不同操作系统和 CPU 需要分别编译产物；不共享同一个二进制文件。

## 模块与边界

[yl_table_core 表格核心](src/yl_table_core/README.md) 默认关闭，按需使用 `--features yl_table_core`。运行 `python src/yl_table_core/demo/build.py` 可单独构建[滚动、表单与子表示例](src/yl_table_core/demo/README.md)，脚本会启用 `yl_table_demo`。

核心算法和上传状态机只在本 crate 维护。`src/lib.rs` 保留旧模块路径的兼容导出，宿主不随目录归类改变调用方式。

- `src/file_core/file_ops.rs`：文件预分配、句柄缓存、定位写、blake3/Merkle 校验、描述计算及稳定 `fc_*` C ABI。
- `src/file_core/file.rs`：Rust 类型化文件描述、整文件哈希、范围校验和完整分片读取；与 C ABI 共用计算实现。
- `src/file_core/receiver*.rs`：服务端分片接收器（VM 单 Go 进程内状态）：**write-through 逐片直写**（accept 直接把调用方数据定位写到临时文件 offset，无应用层内存池/不缓存；写成功才置位，失败返回 IO 由客户端重试）、accepted/persisted 双位图、abandoned 判定与 open 前缓冲、**增量校验**（accept 逐片算叶子、收片过程中按文件序增量算整文件 blake3，乱序片从页缓存回读；complete 只做 O(片数) 比对，不重读整文件）、finalize 坏块清理与异常回退全量 `fc_finalize`；Go 只做 HTTP/鉴权/会话元数据与低频 Redis 快照。按职责拆分：`receiver.rs`（状态与热路径）、`receiver_incremental.rs`（增量校验状态机）、`receiver_finalize.rs`（complete 快/慢路径）、`receiver_bitset.rs`、`receiver_observe.rs`（调优与统计）、`receiver_ffi.rs`（C ABI）。
- `src/net_core/upload_planner/`：测速决策、链路画像与动态分片档位、父链瓶颈、同后端校验、选片、AIMD、自适应期限、重试预算和全链路恢复；调度器按职责拆在 `scheduler/{mod,node,adaptive,dispatch,probe}.rs`，公开 DTO、C ABI 与测试分文件维护。
- `src/net_core/upload/`（`upload` feature）：固定/自适应上传执行循环、秒传、会话重建、取消、旧尝试放弃、普通/快传收尾和入口下载检查。
- `src/net_core/upload/host.rs`：宿主 HTTP、节点切换取消、日志和状态持久化接口，不读取登录凭证或全局配置。
- `src/net_core/upload/bridge.rs`：外部运行时事件桥；Rust 持有任务与请求 ID，宿主执行请求后回报原始响应信封。分片字节通过单独接口取出，不用 JSON/base64 搬大文件。
- `src/net_core/node_selection.rs`、`src/sys_info.rs`：入口选择（连续失败阈值 + 切换冷却 + 健康入口不换）及平台系统采集。
- `src/net_core/mesh.rs`：桌面与 Android 共用的 mesh plan：候选端点轮换、CIDR 排序、握手确认。探测期间中继持续承载目标网段，直连 peer 暂不持有 AllowedIPs；确认后切直连，不再周期性删除探测 peer。
- `examples/mesh_plan.rs` 与 `tests/mesh/nat-acceptance.py`：同一 planner 驱动真实隔离 WireGuard/NAT。运行方法与端口预测边界见 [NAT-ACCEPTANCE.md](tests/mesh/NAT-ACCEPTANCE.md)。
- `include/sys_core.h`：唯一维护的 C ABI 声明，现有 `fc_*` 名称和 ABI v5 保持兼容（v5 新增服务端接收器 `fc_receiver_*` 系列、`FC_ERR_NOT_FOUND`/`FC_ERR_ABANDONED`）。

自适应上传在所有入口暂时断开时返回 `recover` 任务并周期性重新探测，不进入终态；宿主等待 `after_ms` 后继续取任务。恢复期间保留缺失分片和会话，取消语义不变。数据校验失败、重试耗尽和后端不一致不属于可恢复断网。

弱网策略（2026-12）：分片档位按持久化链路画像选（中位带宽 × 2 秒，64KiB~8MiB 封顶），下一次上传自动按新样本重新定档；单片期限由 RTT + 2.5×实测传片时间推出（20~180 秒），超期只算 `chunk_slow`（降窗 + 链路短暂退避 + 分片重排），不再把慢链路移出池；断链按 1s→30s 指数退避重连，即使其它链路仍健康也会自动归池；探测先发 256KiB 小样本，够快再补 2MiB，探测超时按等待时长折算下界带宽入池；剩余分片少于空闲槽位时切尾段模式，优先喂最快的链路。

服务端收片（VM）由 `file_core/receiver` 承担：Go 收到 HTTP 分片后整块交给进程内 receiver，**write-through 逐片定位直写**、接收/落盘位图、abandoned 判定都在 Rust（没有应用层分片内存池，不缓存分片数据）；普通收片热路径不访问 Redis，Go 只在 `snapshot_ready` 信号下低频回写【已落盘】位图快照（约 1s 节流；complete 前无条件快照一次）用于崩溃恢复。write-through 下位图快照最多滞后约 1s，滞后部分客户端重传覆盖写安全。因此服务端接收器按单 Go 进程/单实例部署设计，多实例需实例亲和。

complete 不再对整文件做一次并行 BLAKE3（465MB 约 0.66 CPU 秒 × 多核的峰值）：叶子哈希摊到 accept、整文件哈希摊到收片过程（单线程、随传输期分散；乱序片从页缓存回读补齐），finalize 正常路径只做 O(片数) 比对；只有重启/快传恢复（open 带 persisted 位图，没有增量状态）、chunk 数超过 262144、叶子失配后等异常才回退全量 `fc_finalize`。观测统计（逐片写次数/最大单写/回读字节/增量与全量 finalize、读盘字节）见 `receiver_observe.rs`，仅供测试与运维，不影响 ABI。

write-through 让 accept 的返回即代表“数据已落盘”：写失败直接返回 IO 且不置位（客户端重试本片），不会出现应用层攒批/批量 flush 的长停顿；坏片属于小概率事件，finalize 发现后清位并回退一次全量校验，不需要为它常驻内存。

宿主保留 HTTP 连接/平台证书、登录身份、权限、界面、进度显示、配置落点和应用生命周期。服务端保留 HTTP 鉴权、Redis 会话、数据库及同步业务编排。桌面 `sync_engine`、watcher、WS、剪贴板和窗口等应用模块不属于上传/文件内核。

## 使用与产物

Slint 桌面端 `desktop/` 与旧 Tauri 宿主 `web-view/src-tauri/` 共用 `client_core::api`，启用 `client_core` 时包含 `upload`；`chunked_uploader.rs` 保留原调用接口，只实现宿主适配。

Android `Android/sync_core_jni` 依赖同一核心。`SysUpload.kt` 只泵送 HTTP/进度/会话/持久化事件，`ChunkedUploader.kt` 是平台门面和节点注册表。缺失或过旧的上传 JNI 产物会明确报错，不再回退另一份 Kotlin 上传循环。现有 `SyncCore` 的哈希 JNI 入口与其他业务中的 Java 流式哈希兼容调用仍保留。

HarmonyOS `harmony/products/sunyuanling/build.ps1` 分别为三个 OHOS target 构建同一核心，再把静态库链接进 NAPI `libfilecore.so`。`fc_upload_*` C ABI 复用与 Android 相同的事件桥；ArkTS 只保留 NAPI 参数封送、HTTP 和生命周期，不维护另一份上传或 Merkle 实现。

```powershell
# 测试共享内核（文件、C ABI、调度、执行桥及 mesh plan）
cargo test --manifest-path sys_core/Cargo.toml --features upload --offline
# 桌面检查，需满足当前 Tauri 依赖的工具链要求
cargo +1.90.0 check --manifest-path web-view/src-tauri/Cargo.toml --offline
# Windows Android 完整构建（自动处理 Java UDS 临时目录）
.\Android\gradle-local.ps1 :app:assembleDebug --offline --console=plain --no-daemon
# Android：从 Android/sync_core_jni 执行，需配置 NDK 与 cargo-ndk
cargo ndk -t arm64-v8a -t x86_64 -o ../app/src/main/jniLibs build --release --offline
# HarmonyOS：需安装 OHOS Rust targets 与 DevEco native NDK
.\harmony\products\sunyuanling\build.ps1
```

Android 产出每个 ABI 的 `libsync_core_jni.so`，保持现有 `System.loadLibrary("sync_core_jni")` 名称。JNI `nativeBridgeVersion=1` 检查新增上传桥入口，独立于 C ABI v5。最近一次双 ABI 重建：`arm64-v8a` 1,997,760 B、`x86_64` 2,129,608 B，均含 `MeshPlanner_nativePlan` 入口；尺寸、sha256 与验收环境见 `VALIDATION.md`。

Go 直接使用本目录的 C ABI 产物：仓库根执行 `./sys_core/build.ps1`（Windows GNU）或 `bash sys_core/build.sh`（Linux），生成 `sys_core/lib/libsys_core.a`。`--offline` 等额外参数传递给 Cargo；脚本尊重 `CARGO_TARGET_DIR`，并显式选择本机目标。`lib/` 与 `target/` 为本机产物，不入 Git；`build.sh`、`build.ps1` 随源码跟踪。

开发启动器每次调用 Cargo 检查共享源码，由 Cargo 自己复用未变缓存，再检查库的平台。Go 构建入口用库的 SHA256 作为链接参数，使 Rust-only 更新也会重新链接。旧 `new_server/sync_core/build.*` 仅转发到本目录并复制兼容名称；当前 Go、Docker、build/deploy 直接使用根 sys_core，不再依赖旧库。

后端 Docker 构建仍以 `new_server/` 为上下文，额外传共享核心的命名上下文；标准 `new_server/docker/build.sh` 已自动传入：

```sh
cd new_server
docker build --build-context sys_core=../sys_core -t filesync-server:dev .
```

## 调用约定

- FFI 维持 `panic="unwind"` 与边界 `catch_unwind`，字符串由匹配的 `fc_free_string` 释放。
- 上传描述与传输期间源文件必须保持稳定；读取完整范围，尺寸变化或短读报错，不补零上传。
- `missing=[]` 表示分片已收齐，直接收尾；非法、重复或越界索引拒绝进入执行循环。
- 暂停/取消时释放 Rust Future 或桥任务句柄；固定及自适应路径的子任务均归 `JoinSet` 管理。
- C ABI 删除/移动与定位写的并发约束仍见 `src/file_core/file_ops.rs`；归类不改变原协议和服务端会话规则。
