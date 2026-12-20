# FileSync 设备配对与客户端核心

## 使用

1. 启动支持设备授权的 Go 后端和 Qt 控制台。首次启动会向数据库添加 `pairing_identity` 和 `pairing_grants`。保留原有 JWT 密钥，服务端用它保护身份种子。
2. Android 设置服务器地址，在登录页填写现有非访客账号，点击「使用设备配对登录」。
3. 本机 Qt 控制台打开「设备授权」，刷新，核对账号、设备及两端的 12 位十六进制配对码。只批准本人认可的申请。申请有效期为五分钟。
4. 在手机上确认核对结果。以后客户端进程重启可用本机密钥自动登录。更换入口或服务器身份时，重新核对。换机、清除应用数据后，撤销旧设备授权并重新申请。
5. 手机退出登录会清除本机活动会话并停止同步。要取消设备后续登录资格，请在控制台撤销授权。重新批准后，旧令牌仍无效。

## 协议

- 通过 `POST /v1/pair/challenge` 和 `POST /v1/pair/finish` 完成双方 Ed25519 签名。所有二进制字段用小写 hex。挑战 60 秒有效，提交一次即消费。业务状态码见 JSON 的 `code`。
- 绑定串由版本 `filesync-pair-v1`、服务器公钥、设备公钥、账号、设备 ID 按顺序以 LF 分隔。核对码取 SHA-256 的前六字节，显示为大写 hex。它是身份指纹，不能当成一次性密码。
- 签名消息在绑定串后附上模式（`pair` 或 `login`）、32 字节客户端随机数和 32 字节服务器票据。双方分别签署带 `server`、`client` 前缀的消息。待批准时签署 `pending` 消息，签发会话时签署 `session` 消息并附令牌。字段间均使用 LF。
- 只有显式申请能产生待审批记录。手工确认的配对码与当前双方身份一致，且收到已签名会话后，客户端才保存服务器公钥。自动登录要求已保存身份匹配。
- 沿用 Token 和 Device-Id 请求头。配对令牌有效期 30 分钟，Android 在 25 分钟后下次取用时重新挑战。控制台撤销后，服务端拒绝后续令牌验证，并请求关闭对应的 WebSocket。
- 公网使用 HTTPS。允许回环和内网 IP 通过 HTTP 连接。HTTP 下业务流量及令牌可被能观察链路的人读取，请仅在可信网络使用。

## 进程与存储

`client_core` 为可选 Cargo feature。Android 使用私有 `:client_core` 进程提供 Binder 接口，只有应用自身 UID 可调用。标准模式下此进程托管 JNI、Tokio、SQLite 和 Rust HTTP/WebSocket 客户端，独立服务模式由 filesyncd 持有同一套同步逻辑和长连接。系统可以回收进程，下次调用重新打开数据库。Android 提供前台通知、网络策略、映射设置、设备信息和登录入口。同步事件在 Rust 内直接入队，界面通过 Binder 分批订阅消息副本。同步扫描、文件变化监听、上传调度、下载发布、任务回报、冲突隔离和重试由独立进程中的 Rust 执行。

## 自动同步

- 首次启动、网络恢复、手动补同步及 WS 重连触发全量检查。先读取映射和任务，保护有本地修改的文件，上传本地变更后再交给服务端比对。扫描后再拉一次待执行任务，断开 WS 时也可以完成本轮下载。
- Linux 和 Android 按目录递归注册 inotify。变化合并两秒，文件稳定检查为 400 毫秒。目录移入、移动、子目录创建及队列溢出均触发目录树复查。监听资源不足时由周期检查补齐。全量检查间隔为 1 至 60 分钟，失败按 5 至 120 秒退避。
- Android JobScheduler 保留已有系统补偿机制。用户暂停、取消自动同步或离开允许的网络时，主进程结束当前同步会话。系统回收客户端进程后，由 Android 宿主重新绑定。当前没有注册 Android Init 守护进程。
- 同一映射由一个调度线程管理，最多并行上传两个文件。每个文件沿用 net_core 的分片调度、节点选择和发送阶段通知。配对账号在同一入口续签时原地更新令牌，后续请求使用新会话。下载按块写入 .synctmp，校验长度和 BLAKE3 后再原子发布。
- sync.db 保存基线、已执行任务及待处理事件。隔离维度包括服务器、设备、用户、远端和本地目录。首次导入旧 JSON 时只接收仍存在的文件，并强制复核哈希。旧记录中的缺失文件不会触发远端删除。重设映射后使用新的基线。
- 冲突副本继续采用 .syncpending/<id>/content 和 relative-path。收到决定后按 keep_local 或 accept_server 处理。断线错过决定时，从新增的 GET /v1/sync/conflicts/:id 查询本设备的冲突记录。旧后端仍可通过 WS 接收在线决定。

设备身份首次使用时生成，存放在应用私有的 noBackupFilesDir/client_core。SQLite 仅加密签名种子，AES-256-GCM 的随机密钥单独保存在 device.key。单独复制数据库无法解密。复制整个目录仍有可能迁移身份。应用覆盖更新保留身份。身份保护不依赖 IMEI、MAC 或用户口令。

## 测试

- 在 new_server 执行 `go test ./internal/pairing ./internal/middleware ./internal/localapi ./internal/ws ./internal/app`。
- 在 sys_core 执行 `cargo test --lib --features client_core client_core::`。默认跳过依赖临时回环后端的 fixture。
- 在 sys_core 执行 `cargo test --lib --features client_core loopback_https -- --ignored`。测试需要 Go 工具链，启动回环 TLS 服务，生产配置拒绝测试证书，再由测试客户端单独信任临时 CA 验证路径和请求头。
- 自动同步仪器测试使用普通 meshTest 构建，类名为 `com.sunyuanling.filesync.NativeSyncDeviceTest`。automaticSync 使用缓存目录和本机 HTTP 服务。appRootPolicy 单独验证已授权设备的应用内 Root 和电池豁免恢复。
- 配对仪器测试使用 `-PmeshTest=true -PpairTest=true` 独立包。只在隔离开发环境将 18991 反向映射到本机测试服务。测试账号为 pair_test，设备 ID 为 emulator-5557-test。测试服务须批准该测试身份并提供校验令牌的 /v1/user/verify。普通测试不请求 Root。仅在已授权的测试模拟器传递 `-e rootMode true` 检查现有 Root 电池策略及清理。

## 运行计划

sync/runtime.rs 在私有数据库中保存服务器、备用入口、映射、通知摘要和启动计划。Android 私有 Provider 负责传入设备网络状态和执行前台服务、JobScheduler 等系统调用。主进程退出不会撤销持久任务。普通会话到期需重新登录，设备配对支持后台挑战续期。参见 Android/SYNC_SERVICE.md。

## SQLite 存储约定

SQL 放在本模块的 [sql](sql) 目录中，通过 Rust 的 `include_str!` 在编译时嵌入。运行时无需复制脚本。只有 Mapper 可以引用 SQL 文件和 rusqlite。动态值使用参数绑定，业务字段按列名映射。新增查询时在对应 Mapper 中定义有明确参数和返回类型的方法，不向业务层暴露连接、语句或数据库行。

| 目录 | 数据访问入口 | 维护范围 |
| --- | --- | --- |
| [identity](sql/identity) | [IdentityMapper](storage/mapper.rs) | 身份、设置与数据库版本 |
| [ledger](sql/ledger) | [LedgerMapper](sync/ledger/mapper.rs) | 按映射隔离的基线、任务回执和待处理事件 |
| [runtime](sql/runtime) | [RuntimeMapper](sync/runtime/mapper.rs) | 加密的后台配置、任务与通知快照 |

同步记录由 Ledger 维护内存基线。保存基线成功后才能更新缓存，保存任务回执和清理旧回执在同一事务内完成。

后台写命令在读取快照之前开启立即事务。业务层只返回查询结果或待提交的新状态，存储层负责编解码与加密，RuntimeMapper 负责事务提交和回滚。命令校验失败时不保存中间状态。[command](sync/runtime.rs) 默认以写事务处理新增命令，纯查询须显式登记为只读。

通知快照只接受当前任务的版本号，更新通知本身不推进版本。用户从通知栏暂停后保留任务，主界面再次可见时通过 ui_open 解除暂停。退出登录清除任务后，打开界面也不能恢复原任务。

## 配置类型与离线编辑

[配置模型](sync/runtime/model.rs) 定义偏好、后台模式、通知和命令类型。[任务与映射](sync/mod.rs) 在配置恢复后直接传入同步宿主。新增偏好时应同步更新 Android 的 ConfigManager 和 Rust 的 Preferences，并在字段文档中注明用途及单位。

Android 在设置页本地保存服务器地址，无需先测试连接。远端不可用时，映射页仍可编辑当前服务器已保存的本地路径、启用状态或解除绑定。首次绑定要先获取服务器目录编号。配置以加密快照为准，没有需要手工维护的 YAML 文件。

旧版偏好中的布尔值和数字字符串仅在读取时转换。新写入使用原生布尔值和数字，缺失项由客户端保留当前默认值。网络路由按服务器动态生成键，握手设备信息作为协议载荷透传。

## 多端并发编辑

Android 和桌面共用 [text_merge](../text_merge.rs)。上传或下载成功后，缓存与回执哈希一致的小型 UTF-8 文本。每个文件最大 512 KiB，缓存最多 256 个槽位。缓存未命中、哈希不一致、二进制、行数超过 32768 或比对矩阵超过 400 万单元时，保留分叉交给用户处理。

同一基线上不重叠的行修改可自动合并。此规则只比较文本，不保证程序语义或结构化文档仍然有效。合并结果以服务端当前哈希为基线重新上传，服务端在初始化和提交两个阶段检查目标版本。

无法合并时 Android 把本地副本放在同步根目录下的 .syncpending/<冲突编号>/content，原相对路径写入 relative-path。主目录显示服务器版本。用户选择保留本地或接受远端后，只清理该编号对应的副本，目录中其他条目不递归删除。客户端在清理前持久化回执，清理后向 POST /v1/sync/conflicts/{id}/applied 上报，未确认的回执留待重试。服务端的 resolved_at 与 applied_at 分别记录处理决定及设备完成时间。

[手动传输队列](transfer/README.md) 与自动同步使用独立的任务状态。两者由后台执行，界面只负责提交、控制与订阅。
