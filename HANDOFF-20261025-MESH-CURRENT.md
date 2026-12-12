# FileSync 当前交接：链路状态、内存密钥与隔离验收

交接日期：2026-10-25。这是本轮最终状态，优先于 `HANDOFF-20261025-MESH.md` 的旧运行状态。用户要求尽快结束本轮、交给其他模型；交接后不要擅自继续启动或接管后端。

## 1. 最重要的端口纠正

- 用户最新明确说明：其 IDE 后端仍在 **8891** 运行。这是用户原话，尚未实测核对，不能擅自改写为8991。
- **8992 是助手此前启动的隔离实例**，不是用户刚才重启的 IDE 实例。
- 8992旧实例：`E:\fileSynchronization\project\sys_core\target\mesh-test\syc-mesh-test3.exe`，PID80744，启动时间2026-10-25 16:18:48。用户本轮明确授权停止；已按PID、端口、精确exe路径核对后停止，后续确认PID已退出。
- 用户后续希望：需要时说明具体目的/配置，由用户在IDE手动重启；不要自行管理全部后端生命周期。
- 截图入口 `192.168.31.120:80` 用户已明确为生产。此前记录还有8991生产进程；8891、8991、VM80的关系必须由下一轮确认。**不要把任一入口当成已获准测试库直接登录。**
- 本轮授权的运行验收一直限于8992隔离库。其停止后，反向18992/云12000控制面转发暂时失去该后端是预期现象；不要误判为新网络缺陷。

## 2. 工作区与边界

- Windows工作区 `E:\fileSynchronization\project`，PowerShell，分支agent-dev。
- HEAD `91d94d6 构建修正`；前一提交 `fb54b28 统一 Rust 核心并完善 Android 节点切换与 Mesh 组网`。统一核心构建脚本修正已在91d94d6里，不是本轮待提交补丁。
- 本轮未执行git add/commit/push/分支操作。当前暂存区有 `new_server/scripts/mesh-relay-forward.py`，不是本轮助手执行git add产生；保留暂存区，提交前逐项核对。
- 本轮开始前已有用户版本改动：Android1.4.2、桌面0.1.17；保留。`.claude/`、旧HANDOFF文件也已有，不能清理。
- 提交前必须展示范围、关键差异、验证结果、拟提交说明并等待审核。原来的推送授权不能代替本轮代码审核。
- 先读 `C:/Users/sunyuanling/.codex/AGENTS.md` 与 `.../memories/filesync/MEMORY.md`。旧“禁止root/P2P搁置”已被本次用户对测试模拟器及Mesh工作的明确授权覆盖。
- 不扩展到独立LAN发现/文件互传产品；用户已说暂时不做。
- 生产桌面syc0、Android原应用/filesync、VM syc0、生产NGINX/frps均未进行修复性变更。不要用本轮测试配置覆盖它们。

## 3. 用户最新密钥要求

登录或登录验证成功后获取组网密钥；可重复获取，客户端私钥只驻内存，不保存在本地配置/文件/日志中；身份失效重新通过认证接口获取。

本轮已覆盖**桌面内嵌Windows隧道和Android Mesh**。CLI历史 `keys/*.key`、`wg-config` 导出流程本轮没有迁移，不能声称整个仓库已完全消除私钥落盘；如下一轮要覆盖CLI，应明确纳入范围。

服务端数据库仍允许加密托管私钥。`SYC_VPN_MASTER_KEY` 是服务端加密主密钥，不是客户端WireGuard私钥，也不是JWT。服务端重复下发同一有效设备身份符合用户要求，不必每次登录换公钥。

测试主密钥环境文件由用户授权生成：`sys_core/target/mesh-test/key-hosting.env`，先限制ACL再写入，Git已确认忽略。不要读取/打印/提交其值。用户后来在聊天里提供了IDE设置值；**不要复制进交接、源码、日志或记忆**。

用户确已在IDE设置环境变量并重启，但当时8992始终是旧PID80744，因此8992仍返回500“生成密钥失败”。**不能据此判断用户提供的值无效**，原因是重启了另一个端口的实例。停止旧8992后尚未建立新的8992测试服务。

## 4. 核实的根因与修复

### 4.1 Windows身份/监听端口不一致

只读检查：Windows syc0实际公钥与后端登记的本机公钥不一致，实际监听59208，但心跳固定宣告51821。旧App发现服务UP便返回，没有恢复对端维护或验证身份。

更直接的问题：原 `vpn_update_peers` 用 `wg syncconf` 配合空 `[Interface]`。官方wireguard-tools源码 `config_read_init` 在非addconf模式设置HAS_PRIVATE_KEY/HAS_LISTEN_PORT等标志，省略字段会置零。接口可保持UP而私钥/监听口被重置。因此不只是“缓存未刷新”。

已改：

- `filesync-desktop/src/api/vpn.ts`：恢复维护前读取本机公开身份/端口，核对服务端登记；旧磁盘服务迁移为内存管道服务；运行中再次检测身份/端口；发现不一致重新认证取身份并重建。
- `src/App.vue`：已有UP服务也恢复维护，不再仅心跳；错误可见。
- `src-tauri/src/vpn.rs`：新 `vpn_interface_status` 只查public-key/listen-port及服务公开启动路径，返回memory_backed；`lib.rs`注册。
- 两端更新对端都改用 **addconf + 显式移除过期peer**，保留接口私钥和监听端口。
- 桌面新增启动Promise与身份代际检查；退出/取消等待正在进行的启动完成再停，避免旧登录异步留下迟到的隧道。该异步生命周期尚无GUI验收。

### 4.2 客户端私钥仅驻内存

- 新共享实现 `sys_core/src/windows_tunnel.rs` + `windows_memory_tunnel.ps1`：Rust经stdin把配置交给隐藏PowerShell；创建只允许当前用户/System/Administrators访问的一次性命名管道；系统WireGuard服务从管道读取配置。私钥不出现在命令行、环境变量、磁盘文件。
- 服务设置demand启动，重启系统后不能从旧配置恢复私钥，需重新通过登录认证恢复。UI“开机自启客户端”与“无需登录即可自动恢复密钥”需区分。
- 桌面 `vpn_up_embedded` 使用共享实现。升级后的代码在正常重建自有syc0时删除已知旧路径 `ProgramData\syc\syc0.conf`，不读取文件；**该迁移代码未在现有生产syc0执行**。
- `api/user/userApi.ts`：login/verify成功后预取身份；`api/vpn.ts`只在模块内存持有，启动允许重新获取；`router/useRouter.ts`在退出/身份失效时清内存并停止隧道。
- `api/http.ts` 原响应console日志会被consoleBridge落盘。现在隐藏 `/vpn/identity`、`/vpn/auto-enroll`、`/vpn/register` 的响应正文，并隐藏其解析错误原文，防止私钥随日志落盘。
- Android `Request.saveToken`后调用 `MeshController.afterAuthentication`；改为无公钥auto-enroll再请求identity，替代原本地KeyPair登记。
- Android Root的WgQuickBackend会写临时配置，故只给它公开的全零占位私钥；真实密钥由新 `RootMemoryIdentity.install` 经su子进程stdin直接交给wg。不把真实key放进RootShell命令/日志/文件。GoBackend则使用内存Config。
- Android服务端登记公钥变化时重新获取身份，重新配置内核；退出/断开清内存。

### 4.3 Ping输入与状态展示

- `src/views/vpn/Mesh.vue`：每5秒刷新不再覆盖Ping目标；只初始化一次默认服务器地址。增加“本机链路”列，区分本机/直连握手/服务器握手/中继待测/未验证；显示实际直连端点、维护错误。
- `src/utils/meshLinkState.ts`：新鲜握手**且实际拥有目标/32**才显示direct；只有服务器握手不能证明对端可达。5个新测试。
- Go `internal/vpn/admin.go`：总览端点采用LAN候选与实际观察端点，不只读心跳经常为空的Endpoint；返回pubkey/candidates。
- Android `MeshController.State` 增加物理网络、后端类型、逐设备端点/握手/流量/模式；5秒发布状态。
- `MeshScreen.kt`显示当前Wi-Fi/地址/系统VPN占用、Root或系统后端、流量和逐设备状态，仍可取消连接。
- 新 `MeshForegroundService.kt` 常驻通知同步上述状态，有断开动作；Manifest specialUse前台服务。Android13+页面申请通知权限。

### 4.4 中继转发

- Android生产原接口 .5→.4 原先已实测ping3/3成功TTL64，实际LAN直连到192.168.31.170:51821；不能说整个LAN都不通。
- Windows .1→.4/.5当时失败。
- VM生产syc0只读发现ip_forward=1、FORWARD默认DROP，没有看到syc0→syc0放行规则。未改生产规则；是否仍有其他主机规则限制需运行时确认。
- 新 `new_server/scripts/mesh-relay-forward.py` 是**手动、显式设备对**的check/apply/remove工具；仅允许172.1/16内两个明确地址、验证WG已有/32，只添加带注释的接口内双向精确规则，不清防火墙、不改策略/sysctl/NAT、不自动开放所有组。
- 这不是自动ACL同步实现。生产部署与设备对授权仍需审核，不能宣称生产中继已修复。

## 5. 已验证与未验证，严格分开

### 最新已通过

- Desktop `cargo +1.90.0 check --offline` exit0（36项既有warning）。
- `vue-tsc --noEmit` 最新身份代际/取消改动后exit0。
- 桌面Node单测29/29（原24+链路/身份5）；不覆盖最新完整异步生命周期。
- sys_core `cargo test --features upload --offline`：49/49（41+5+3）。
- Go `go test ./internal/vpn ./config`通过；admin.go已gofmt。未部署新Go到生产。
- 新独立Android MeshTest主包与instrumentation构建通过。
- Windows **与桌面共用的sys_core实现**，例子 `sys_core/examples/windows_memory_tunnel.rs`，创建fs-memory-test、命名管道输入、更新公开peer后公钥/51827不变、最终卸载。证据 `sys_core/target/mesh-test/windows-shared-memory-result.txt`：PASS，真实ExitCode=0。
- Android **与产品共用的RootMemoryIdentity** 独立内核测试 `MeshMemoryDeviceTest`，公开零占位启动fs-key-test、真实key经stdin注入、两次addconf后公钥/51825不变、清理接口；OK(1 test)，0.804秒。
- Docker隔离中继测试 `relay-firewall-acceptance.py`：真实sys_core planner决定/32走中继，FORWARD DROP复现失败；应用指定设备对规则后ping3/3、TTL63，移除后恢复隔离。已通过，测试接口自动清理。

### 早期通过，但不等于最新内存身份流程通过

- 独立Android包旧流程LAN：10.564秒、OK(1 test)。云12000+界面持续：70.833秒、OK(1 test)。通知出现/断开移除，Clash handle保持；页面和通知已截图实际检查。
- 随后端点刷新试验：接口编号113不变，候选51823→51824确已应用；但结束HTTP超时，暴露syncconf重置身份/端口。该旧失败不能隐藏。
- 已修为addconf，且独立两端内核测试已验证身份/端口保持；**完整最新安卓“登录后服务器下发身份→Root→云中转HTTP”还没通过**，因为8992未配置托管主密钥，之后旧实例被停。

### 明确未完成

- 新8992测试服务与IDE配置对齐；再跑最新LAN/Cloud长连接+端点变更+HTTP，验证没有更新后断流。
- 最新桌面GUI（不能在生产syc0上直接试新逻辑）；完整登录/退出/账号切换/服务器换节点/密钥变更竞态。
- Android通知“断开动作”点击本身尚未实测；已测controller断开后通知移除。
- 最新无root系统VPN流程、Clash非root不抢占未测。
- 新Windows LAN peer临时fixture本轮未重建。当前生产overlay与测试网段重叠，先评估全局Windows路由冲突，不要直接加.4本机地址影响生产流量。
- 未重新跑完整多分钟NAT阶段验收；之前的planner NAT证据仍是历史结果。未实现步长不确定的并发端口预测。
- CLI的历史私钥文件流程未迁移。

## 6. 隔离Android方案与路径

避免覆盖正在运行生产APK或登录信息：新增buildType meshTest：

- 主包 `com.sunyuanling.filesync.meshtest`，测试包 `.meshtest.test`。
- 接口 `filesync-test`，监听51823；优先规则999，selector含当前app uidrange，只影响测试包。生产filesync规则1000保留。
- ConfigManager使用 `/sdcard/FileSync-mesh-test/config.conf`；不读取/覆盖生产 `/sdcard/FileSync/config.conf`。私有DataStore也因包名分离。
- meshTest复用src/debug/res中的测试CA；新增测试专用MeshStatusTestActivity显示真正的MeshScreen。正常debug/release无此Activity。
- KernelSU已通过正常UI只给新meshtest包授权Root；新包通知/外部存储权限已授予。
- androidTest Provider改为`${applicationId}.dragfiles`，解决与旧测试包冲突；DragSourceActivity配套动态authority。
- `run-android-acceptance.ps1 -Isolated`根据测试接口的公开公钥匹配测试后端设备，不再假定SSAID或地址。`-Cloud`走云测试入口，`-ShowScreen`保持60秒用于查看页面。
- `windows-peer-test.ps1`适配动态测试地址/端口，尚未复测；旧硬编码.3/51821被移除。

APK：`Android/app/build/outputs/apk/meshTest/app-meshTest.apk`；instrumentation：`.../apk/androidTest/meshTest/app-meshTest-androidTest.apk`。最新包已装入独立测试应用，未覆盖生产包。

## 7. 基础设施、工具与命令

- Windows .100；Android `192.168.31.182:5557`，另有16416/15555。不要操作127.0.0.1:16384。
- adb `C:/Users/sunyuanling/AppData/Local/Android/Sdk/platform-tools/adb.exe`。root仅限用户授权空模拟器。嵌套shell要把 `su -c '整个命令'` 作为一个shell参数。
- **禁止 `wg show ... dump` / showconf / private-key**；只查public-key/listen-port/peers/endpoints/allowed-ips/latest-handshakes/transfer。
- Android WG工具在 `/data/user/0/<包名>/code_cache/bin/wg`，普通PATH无wg。RootShell工具PATH只对其自身有效，stdin注入使用绝对路径。
- Gradle用 `Android/gradle-local.ps1`，JDK C:/jdk21；它通过进程局部 `jdk.net.unixdomain.tmpdir` 解决Windows loopback错误，真实透传退出码。不要为此关闭全局防火墙/安全软件。
- 构建：在Android执行 `./gradle-local.ps1 -PmeshTest=true :app:assembleMeshTest :app:assembleMeshTestAndroidTest --offline --console=plain --no-daemon`。
- 独立内核测试：`adb -s 192.168.31.182:5557 shell am instrument -w -r -e class com.sunyuanling.filesync.MeshMemoryDeviceTest com.sunyuanling.filesync.meshtest.test/androidx.test.runner.AndroidJUnitRunner`。
- Windows共享内存验收：`cargo build --manifest-path sys_core/Cargo.toml --example windows_memory_tunnel --offline`，再以UAC隐藏运行 `sys_core/tests/mesh/run-windows-memory-acceptance.ps1`。脚本只操作fs-memory-test并保存真实退出码，不能用于生产syc0。
- Vue检查在filesync-desktop执行 `npx vue-tsc --noEmit`、`npm run test:unit`。
- Rust桌面在filesync-desktop/src-tauri执行 `cargo +1.90.0 check --manifest-path Cargo.toml --target-dir ../../sys_core/target/desktop-check --offline`。
- Go工具 `C:/Program Files/Go/bin/go.exe`；MinGW gcc在WinGet的BrechtSanders.WinLibs.POSIX.MSVCRT目录，临时加入PATH；CGO_ENABLED=1、GOCACHE指向sys_core/target/go-cache。
- 用户IDE启动 `go build ... syc-file/cmd/dev` 再运行该开发入口；它检查统一Rust库后构建真实server，环境继承IDE，服务工作目录固定new_server。`SYC_CONFIG_DIR`指定配置目录，未指定则new_server/config；**不要误用生产默认配置做隔离测试**。当前无SYC_SERVER_PORT显式绑定，端口来自选定YAML的server.port。
- VM `ssh vm`，192.168.31.120；云 `root@ali.sunyuanling.cn`，8.137.77.99。用户授权用现有SSH密钥进行正常认证，不准打印私钥。
- 云12000TCP/UDP、18992/18993隧道、VM filesync-mesh-test-gw及filesync-mesh-nat-*容器此前保留。8992已停，其他设施本轮收尾未再次核实；不要Docker prune或重建生产网络。
- Docker中继验收临时副本 `/tmp/filesync-nat-acceptance`：`python3 .../sys_core/tests/mesh/relay-firewall-acceptance.py .../sys_core/target/debug/examples/mesh_plan .../mesh-relay-forward.py`。只操作前缀匹配的测试namespace。
- 工具调用用functions.exec编排，命令结果可能返回session_id，需write_stdin收尾才有真实退出码。apply_patch偶有“前半已应用后报错”，必须先检查当前源码再重试，不能重复插入。
- 自动审批曾拒绝完整进程命令行/敏感配置定位；后续即使用户授权也要求不展示秘密。最终未读取进程环境、私钥或生产配置。不要重试内存/命令行探查；用户现改为IDE配合重启。

## 8. 证据与下一轮最短路径

- 图片：`sys_core/target/mesh-test/mesh-state-page.png`、`mesh-state-notification.png`。是旧身份流程、真实新状态UI的验收图，不证明最新托管登录流程。
- 旧通过：`state-isolated-lan.txt`、`state-isolated-cloud.txt`。
- 旧刷新失败：`state-refresh-lan.txt`。
- 最新完整流程因托管未配置失败：`memory-identity-cloud.txt`；不要当成成功证据。
- Windows核心成功：`windows-shared-memory-result.txt`。
- Android内核成功输出在本轮工具记录，0.804秒OK(1 test)，未额外写日志文件。
- 生产只读Windows状态：`live-windows-public.json`，无私钥；脚本capture-live-windows.ps1需要UAC，仅公开状态。

下一轮先和用户对齐IDE **8891** 的数据源/角色以及如何建立隔离8992，不要再反复让用户重启错误实例。之后只需恢复8992及原代理映射，再跑两轮最新Android验收、端点刷新数据面验证；桌面GUI另用隔离环境。完成后提交前按约定展示diff并等待审核。
