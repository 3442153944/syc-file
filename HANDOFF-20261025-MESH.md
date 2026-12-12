# FileSync 交接：共享 Rust 核心、Android 节点切换与 Mesh

> 后续已更新：请先读 [HANDOFF-20261025-MESH-CURRENT.md](HANDOFF-20261025-MESH-CURRENT.md)。下文是历史记录，8992旧实例现已停止；用户IDE端口最新说明为8891。最新内存密钥与状态修复、验证边界以新交接文件为准。

交接日期：2026-10-25。工作目录：`E:/fileSynchronization/project`，Windows PowerShell。本文区分已实际验证与最后尚未验证的源代码。运行环境描述是本任务最后观察状态，接手时需重新核实进程和连接，不能假设所有临时服务一直存活。

## 1. 用户目标与授权边界

用户最初要求把桌面 Rust 文件操作、上传内核统一到根目录 `sys_core`，Android、Go 服务端消费同一套 Rust 产物。后续主要目标：

1. Android 手动节点切换、网络变化后的自动切换。
2. Android 接入 P2P/WireGuard，修复同 LAN 仍不能直连的情况；失败要能中继。
3. VM Docker 模拟对称 NAT，验证回退中继。
4. 测试设备通过云 NGINX/frp 接入、原始 IP 丢失时仍可通信。
5. Android 有 root 时新建独立 WireGuard 接口，不占用 Clash 的单一 VpnService；无 root 时考虑 Clash 共存。
6. 修正 Android 启动图标裁剪，记录 Gradle loopback 问题解决方法。

用户最新说明：Clash 已安装且配置完成，允许实际开启并测试。我们已经通过 Android 正常 UI 启动 Clash、确认系统 VPN 授权；尚未完成与 FileSync root Mesh 同时运行的验收。

先读 `C:/Users/sunyuanling/.codex/AGENTS.md`、`C:/Users/sunyuanling/.codex/memories/filesync/MEMORY.md`，技术细节按需读 `TECHNICAL.md`、`SOURCES.md`。旧文件中“禁止 root”“P2P 已搁置”“统一 Rust 仅历史想法”被本次用户明确要求覆盖：本次允许该空白测试模拟器 root、主动做 P2P 和 Rust 整理。

禁止擅自创建/删除分支、commit、push。我们未执行这些 Git 操作。工作区有大量已有与本次改动，保留；部分条目已暂存，不代表已经获准提交，不要自行清空暂存区。交接时 `git status --short` 还出现 `AD new_server/Android/app/src/debug/res/xml/network_security_config.xml`，实际正确目录是根 `Android/app/src/debug/`；需要检查该异常暂存项来源，但不要未经审核更改暂存区。`.claude/` 未跟踪文件不属于本次明确整理对象。

凭据只按用途使用，不打印私钥或应用会话。用户已明确允许使用本机/VM 现存 SSH 私钥认证。测试 app 账号是 `admin`，密码已在原对话提供，故本文不复制密码；运行测试通过参数传入，不写源代码/日志/记忆。测试后端使用开发库，不允许误指向生产库。

## 2. 机器、连接、重要端口

| 环境 | 地址/入口 | 说明 |
|---|---|---|
| Windows 开发机 | `192.168.31.100` | 本仓库、Android SDK、Rust/Go、测试服务 |
| Android 空白 root 模拟器 | `192.168.31.182:5557` | 16416、15555 也指向同一台；统一用 5557 |
| 另一个 adb 设备 | `127.0.0.1:16384` | 不要混用或修改 |
| Linux VM | `192.168.31.120`，`ssh vm` | root 密钥认证；MySQL/Redis，Docker 隔离测试 |
| 阿里云 | `ali.sunyuanling.cn` / `8.137.77.99` | **现有生产环境**；只用新建隔离测试代理 |
| 原 Windows 后端 | `8991` | 未停止、未替换 |
| 本次独立测试后端 | Windows `8992` | 单独构建的 exe、同现有开发配置，监督进程关闭 |
| 云测试 HTTP API | `https://8.137.77.99:12000` | TCP 12000 独立 NGINX，通过 SSH 反向隧道回 8992 |
| 云测试 WireGuard 转发 | `8.137.77.99:12000` UDP | UDP-over-SSH 临时数据面实验，与 TCP 同端口号 |
| VM 测试网关 | VM UDP `51822` → 容器 `51820` | 容器 `filesync-mesh-test-gw`，WG 地址 `172.1.0.254` |
| Android root WG | `filesync`，UDP `51821` | 独立内核接口 |
| Windows 原 WG | `syc0`，`172.1.0.1`，UDP `51821` | **已有接口，不要停止或改配置** |
| Windows 本次临时 WG | `fs-mesh-test`，`172.1.0.4`，UDP `51823` | 已清理；临时 HTTP 进程可能仍在 |

SSH 云命令：`ssh -o BatchMode=yes -i C:/Users/sunyuanling/.ssh/id_ed25519 root@ali.sunyuanling.cn`。不要 cat 私钥。

云 TCP 12000 曾遇到 HTTP ICP 拦截，域名 HTTPS 在 Windows/Android 连接重置、VM 可用；IP HTTPS + 独立测试 CA 可以用。因此当前测试指定 IP。不能把这个现象归因于应用打洞代码。

## 3. 工具与构建方法

本机 adb：`C:/Users/sunyuanling/AppData/Local/Android/Sdk/platform-tools/adb.exe`。命令都显式加 `-s 192.168.31.182:5557`。需要 root 的测试调用该测试机的 `su` 已有用户授权。

```powershell
# Android 构建，工作目录 Android
./gradle-local.ps1 :app:assembleDebug :app:assembleDebugAndroidTest --offline --console=plain --no-daemon

# 共享 Rust 测试，仓库根目录
cargo test --manifest-path sys_core/Cargo.toml --features upload --offline

# 桌面 Rust 检查，优先在 filesync-desktop/src-tauri 使用项目固定工具链
cargo +1.90.0 check --manifest-path filesync-desktop/src-tauri/Cargo.toml --target-dir sys_core/target/desktop-check --offline

# JNI 双 ABI，工作目录 Android/sync_core_jni
$env:ANDROID_NDK_HOME='F:\download\android-ndk-r27d'
cargo ndk -t arm64-v8a -t x86_64 -o ../app/src/main/jniLibs build --release --offline

# Vue，工作目录 filesync-desktop
npx vue-tsc --noEmit

# Go VPN 单测，工作目录 new_server
& 'C:/Program Files/Go/bin/go.exe' test ./internal/vpn
```

上面桌面 `--manifest-path` 是仓库根执行示例；如果切到 `src-tauri`，相应改为 `Cargo.toml` 与根绝对 target 路径，避免重复路径。

完整 Go cgo 构建需要 GCC：在 `C:/Users/sunyuanling/AppData/Local/Microsoft/WinGet/Packages/BrechtSanders.WinLibs.POSIX.MSVCRT_Microsoft.Winget.Source_8wekyb3d8bbwe` 下找 `gcc.exe`，将其父目录临时加 PATH；设 `CGO_ENABLED=1`、`GOCACHE=E:/fileSynchronization/project/sys_core/target/go-cache`。`go build -o ../sys_core/target/mesh-test/syc-mesh-testN.exe ./cmd`，运行中的 exe 被锁时换 N，不要覆盖/停止原后端。

JDK 位于 `C:/jdk21`，另有缓存 JBR 21.0.11；Gradle 9.4.1、AGP 9.2.1、Kotlin 2.4。本地依赖已缓存，优先 offline。

工具陷阱：

- sandbox 下 SDK、用户 Gradle cache、SSH、某些写入会拒绝访问，使用有明确用途的 `require_escalated`，不要误认为 adb 设备离线。
- `apply_patch` 曾出现“部分写入后返回匹配失败”，重复整段会产生重复字段/函数。失败后先 rg 检查，不要直接重放。Go `LANEndpoints`、Rust `local_networks/rank_endpoint` 重复已清过。
- Python 读写中文源文件必须 `encoding='utf-8'`，默认 GBK 会出错。
- PowerShell 双引号中的 `$()` 会本地求值。远程复杂脚本写本地文件、scp 后执行，避免命令注入和误执行。
- 不要用尾部过滤器掩盖 Gradle/测试真实退出码；不需要重启/安装整套工具链。

## 4. 已完成的共享核心、图标与 loopback

根 `sys_core` 是实际 Rust 核心，版本 0.2.0；`new_server/sync_core` 变为兼容 shim，保留 C ABI `fc_*`。桌面分块上传逻辑移入共享核心，宿主只实现 HTTP、配置与日志适配；Android JNI/Kotlin 通过同一 Rust 上传 bridge，避免第二套上传算法。包含文件 read/describe/hash、协议数据结构、节点选择、上传 planner 等。Go 头文件/构建/Docker named context 已调整。

相关：`sys_core/README.md`、`sys_core/VALIDATION.md`、`Android/sync_core_jni/src/upload.rs`、`Android/.../core/SysUpload.kt`、桌面 `src-tauri/src/chunked_uploader.rs`。

原有核心 35 个测试（27 单元 +5 bridge +3 文件）通过；增加 Mesh 后之前是 38 个通过。JNI HTTP 实测包含固定/自适应分块、404 重建、快速分享 Range、空文件、取消。桌面 cargo check、Android 双 ABI、APK 构建通过过。`app_process` 退出 SIGSEGV 139 在旧 JNI 与纯 Java 对照也有，未归因新核心；正常 app/instrumentation 能运行。

图标 adaptive foreground 四边 inset 19%，安全图像约 66dp；已安装并看过真实 launcher，裁剪改善。文件 `Android/app/src/main/res/drawable/ic_launcher_foreground_safe.xml` 与两个 adaptive icon XML。

`Unable to establish loopback connection` 的实际链路为 `Selector.open -> WEPollSelectorImpl -> PipeImpl -> UnixDomainSockets.connect0`，末尾 `Invalid argument: connect`。指定短、可写 Unix-domain socket 临时目录解决。`Android/gradle-local.ps1` 用进程级 `JAVA_TOOL_OPTIONS` 设置 `-Djdk.net.unixdomain.tmpdir=.../Android/.gradle/uds`，传递参数与退出码，结束恢复环境。两个 JDK 的 selector probe 与完整构建通过。**未查明默认目录根因，不要声称是防火墙。**

用户要求记一笔，已写且回读：`C:/Users/sunyuanling/.codex/memories/extensions/ad_hoc/notes/20261025-filesync-gradle-loopback.md`。不用再重复写旧记忆文件。

## 5. Android 节点与 Mesh 改动

- `network/NodeFailover.kt`：Mutex 串行检测/手动切换；手动选择在关闭自动模式时也生效；同后端校验依赖共享 Rust NodeSelector；按配置 realm 持久化选择；网络 callback + 30 秒检测；切换通知已有 WebSocket 重连。`FailoverSettings.kt` 新增健康节点和手动按钮。保存备选节点不再清掉当前选择。
- WireGuard 官方 Maven `com.wireguard.android:tunnel:1.0.20260102`。`mesh/MeshController.kt`：客户端本地生成密钥，auto-enroll 公钥，检查回包 self 公钥一致。root 用官方 `WgQuickBackend`、`setMultipleTunnels(true)`，接口 `filesync`；无 root 用 `GoBackend`。
- 15 秒拉 peers、heartbeat，LAN candidates、共享 Rust route plan、fresh handshake/counters。root 只执行 public `wg show ... latest-handshakes/transfer`；**不要使用会把私钥输出进 RootShell 日志的完整 dump/getStatistics 路径**。
- `mesh/MeshScreen.kt`：设置入口“P2P组网”；root 绕过系统 VPN 申请，非 root 检测已有 VPN 并拒绝抢占。注销清除 token 时断开 Mesh。
- `mesh/ClashProxyCard.kt` 新增复制公开 SOCKS5 Clash 配置片段，Windows mixed port 默认 7897，只覆盖 `172.1.0.0/16`；该方案仅 TCP，不能声称已实现无 root UDP Mesh。此卡片属于最后一批待编译源代码。
- 新 `core/MeshPlanner.kt`、JNI nativePlan 接共享 `sys_core/src/mesh.rs`。

## 6. Rust planner、Go 服务端与桌面改动

共享 `sys_core/src/mesh.rs`：候选 endpoint 轮换（每个约 30 秒）、LAN/public/server候选，fresh confirmed endpoint 保持；直连失败时移除该 direct peer 并将其 AllowedIPs 交给服务器，避免重叠路由黑洞。无效 loopback/unspecified 地址剔除。

**最后新增尚待验证**：`local_networks` IPv4 CIDR 输入，排序为同实际 LAN、public/DNS、其他 private，解决虚拟网卡候选压过物理 LAN。曾重复插入，已清理为各一份，但仍需 cargo fmt + 单测 + JNI 双 ABI 重建。confirmed endpoint 当前只接受候选列表内地址；是否支持已认证 WG roam 地址可再评估。

Go：`internal/vpn/candidates.go`、测试，模型 LANEndpoints JSON，heartbeat 收 LAN，Peers 下发候选；auto-enroll 支持客户端公钥。真实测试发现轮换更新写 `pubkey` 而 GORM 列是 `pub_key` 且错误被忽略，已修列名、检查错误、清旧端点；Android 增加公钥一致断言。

可选 VPN 环境变量显式绑定：`SYC_VPN_SERVER_PUBKEY`、`SYC_VPN_SERVER_ENDPOINT`、`SYC_VPN_SERVER_INTERFACE`、`SYC_VPN_SERVER_WG_PORT`；最后新增 `SYC_VPN_SERVER_LAN_ENDPOINTS` / `server_lan_endpoints`。不要根据 HTTP 代理地址猜 WG 地址。最新 Link 状态改为 unknown，让客户端用真实 handshake 判断；最新改动需 gofmt、Go 测试/构建。

桌面 `src-tauri/src/vpn.rs` 新增 commands：`vpn_mesh_plan`、`vpn_peer_status`、`vpn_update_peers`、`vpn_lan_endpoints`，已注册。Windows GetAdaptersAddresses 获取 LAN 端点/最新 CIDR；public wg queries 获握手；`wg syncconf syc0` 更新 peers，不重启整条 tunnel。netsh 路由错误目前可能被忽略，需复核。**不允许直接在原 syc0 上调用新更新接口做实验。**

`src/api/vpn.ts` 接共享 planner，按当前 endpoint 尝试时间判断 fresh handshake，15 秒同步，防并发，差异指纹检测删除 peers；不长期持有私钥。新增 LAN heartbeat。`api/net.ts`、`NodeSwitcher.vue`、`views/monitor/Network.vue` 状态使用实际握手，服务器握手称“服务器已握手”，不冒充端到端直连。最新 CIDR/状态代码未做最终 cargo check/vue-tsc。

补充官方签名 `wg.exe` 到 `filesync-desktop/src-tauri/resources/wireguard/wg.exe`，来源本机正式 WireGuard tools，签名 WireGuard LLC，版本 `1.0.20260223`，SHA256 `37DDC3A1A456DE26C8927F25001A86518C5027DCB6EB91BB77780FCF7CA9EB17`；README 与获取脚本更新。已有 bundled wireguard.exe 与安装版版本不同，临时 Windows 测试用安装版，避免替换现有驱动。

## 7. 真实验收证据与限制

Android instrumentation：`Android/app/src/androidTest/java/com/sunyuanling/filesync/MeshDeviceTest.kt`。参数名：`testBase`、`testPassword`、`testProxy`、可选 `testMeshViaProxy=true`、`testPeerUrl`。testBase 固定检查 `http://192.168.31.100:8992`。默认 runner 通过 Android build 配置核实后再执行。

测试登录正常 TEST app，ConfigManager.save 持久化开发入口，已通过 appops 给该 app `MANAGE_EXTERNAL_STORAGE allow`。不打印 token。自动切换测试仅加一条精确到本机 8992 的 Android OUTPUT REJECT 规则，finally 删除。

已经通过的真实测试：

| 场景 | 证据 |
|---|---|
| 自动模式关闭仍手动切换 | LAN→云代理→LAN 断言通过 |
| LAN 后端暂不可达，自动回退代理 | 精确 REJECT 8992 后选择云入口，finally 清规则；instrumentation OK |
| Android root WG→Docker网关 HTTP | `172.1.0.254:18080/probe.txt` 返回 `filesync-mesh-fixture`；约19.923秒/1test |
| Android→Windows 实际 LAN WG | 临时 `fs-mesh-test`；`172.1.0.4:18082/probe.txt` 返回 `filesync-windows-lan-fixture`；Windows记录源172.1.0.3 GET200、WG endpoint192.168.31.182:51821；约20.069秒/1test |
| API 与 WG 均经云测试12000 | `testMeshViaProxy=true`；约21.018秒/1test；网关看到 WG源192.168.31.100:55552，非Android.182，丢原IP仍HTTP成功 |
| Docker 对称NAT直连失败→中继 | relay 观察40010映射，去对端实际40011；强制direct失败断言通过；手工应用与planner一致的中继AllowedIPs后 ping3/3、TTL63、中继计数增长 |

最后一个 NAT 数据面脚本真实，但路由阶段由脚本手工应用，不等于已验证 Android 在该 NAT 拓扑中自动完成全流程。Windows LAN 测试验证实际 WireGuard 传输，未验证桌面 GUI/Tauri 新命令。最后几批源代码变更发生于上述通过之后，必须重新构建，不能复用旧通过声明。

## 8. 最新 Clash 状态：接手第一项

包名 `com.github.metacubex.clash.meta`。正常 UI 启动、点击“点此启动”、系统“网络连接请求”点“确定”后，已观察 Android `tun0 172.19.0.1/30`。未读取私有配置或代理密码。

通过 adb 可继续正常 UI：`monkey -p com.github.metacubex.clash.meta -c android.intent.category.LAUNCHER 1`，`uiautomator dump` 只读取公开文字/按钮，测试后删除自己的 XML。必要时返回主页看“已运行”。不要覆盖用户现有订阅/代理配置。

要在 instrumentation 增加 `expectClash`：记录 ConnectivityManager 的 VPN network handle，断言 Mesh 前、中、后保持同一 Clash VPN，root WG handshake/HTTP照常成功。

已见系统 policy rules：Clash tun0 表有优先级16000/17000/24000等，24000覆盖普通应用默认流量。WgQuick Android 的保护标记可能只保护 WG UDP，应用访问172.1网段是否被Clash接走必须实测。若失败，再考虑在自有 mesh 路由表上新增仅 `to172.1.0.0/16` 的优先规则并完整清理，不要修改/清空 Clash 全局规则。先查 `ip -4 route show table all dev filesync` 确认自己的表，不硬编码未证实 table ID。

无 root 路径当前行为是阻止抢占已有 VPN；尚未实际验收无 root full mesh。Clash SOCKS 配置卡仅 TCP，明确限制。

## 9. 临时基础设施、恢复与清理

云 `/tmp/filesync-mesh-test-20261025/` 内独立 NGINX配置、pid、日志、7天证书。只对此实例 reload：`nginx -p /tmp/filesync-mesh-test-20261025/ -c nginx.conf -s reload`。**不能 reload/替换生产 NGINX/frps。**

Android debug NSC 与 CA：`Android/app/src/debug/res/xml/network_security_config.xml`、`.../raw/filesync_mesh_test_ca.pem`。仅 debug 信任该独立 CA（ali/IP），main不变；证书约11月1日到期。私钥仅云 `/tmp/.../test.key`。是否保留测试CA和入口应在结束时明确，不能把它当长期生产方案。

最后观察的独立隧道/进程（会话号只是本任务工具句柄，其他模型不一定能复用，应按进程、路径、端口检查）：

- 测试后端 `sys_core/target/mesh-test/syc-mesh-test3.exe`，session60685，日志 `backend4.log`。环境：`SYC_SKIP_SUPERVISOR=1`、`server.port=8992`、`SYC_VPN_SERVER_ENDPOINT=8.137.77.99:12000`、`SYC_VPN_SERVER_PUBKEY=trxvks9gW8nwMqbg7+/A3rTKLPz0WQl9uhurwL/okls=`；沿用现有开发配置，不额外提取数据库密码。
- SSH云反向 `127.0.0.1:18992 -> Windows8992`，session35035；旧18991→8991 session32455已闲置待清。
- `sys_core/tests/mesh/udp_tunnel.py` origin Windows TCP127.0.0.1:18994→UDPVM:51822，session98279；SSH云18993→Windows18994 session9492；cloud edge UDP12000→云TCP18993 session44135。是测试 fixture，非生产转发实现。
- VM容器 `filesync-mesh-test-gw` 保留，独立HTTP fixture18080与WG，公钥如上；按新Android公钥更新其peer。Android设备ID（app SSAID）`78a4307cb3ce978b`，不同于 adb settings 所见ID，不要混用。
- 对称NAT脚本 `sys_core/tests/mesh/symmetric-nat.sh`、`verify-symmetric-nat.sh`，VM `/tmp/filesync-symmetric-nat.sh` 等。网络前缀 `filesync-mesh-nat-`，10.230/10.231/10.232；容器 peer-a/peer-b/router-a/router-b/relay。清理仅运行该脚本 `down`，不要 prune Docker。wg临时密钥因AppArmor需在自有 `/etc/wireguard/filesync-mesh-test.XXXXXX`，脚本trap删除；不要关闭宿主AppArmor。
- Windows脚本 `sys_core/tests/mesh/windows-peer-test.ps1` 启动独立UAC测试，3分钟/stopfile后清自有service、防火墙、私钥配置。`target/mesh-test/windows-cleaned.txt` 已记录 cleaned；原syc0保留。HTTP Python session8715可能还运行，接口已清需停止自己的进程。
- Android空白模拟器此前按用户要求取消ADB认证、打开3端口、清测试机过滤/锁屏，启动hook `/data/adb/service.d/90-filesync-test-open-adb.sh`。恢复脚本 `/data/local/tmp/filesync-emulator-network-20261025-01a171a2/restore.sh`。SELinux原本已Permissive，不能把它归因本次更改。不要套用到其他设备。

最后交接的轻量复查中普通 sandbox 执行 adb 遭“拒绝访问”，未刷新实时设备状态；Windows监听查询也没有可靠输出。接手应使用已授权的适当执行权限核实，不要把文中最后观察状态说成刚刚重新验证。

## 10. 建议下一步顺序

1. 核实工作区、Android5557、Clash tun0、测试8992/云12000/VM网关现状，保护原8991、syc0及云生产。
2. 完成最后Rust CIDR排序单测（同LAN优先、server候选、confirmed）、cargo fmt/test；重建JNI双ABI。
3. 完善 Android Mesh 生命周期：HTTP execute/body 当前阻塞取消不完整；应让整次call可取消。瞬时网络错误目前可能关闭WG，建议连接中保留接口并触发failover/retry，401/403/404等停止。UI busy时应允许取消；disconnect cancelAndJoin结束后的state需防新session竞态。新卡片后页面需支持滚动。不要直接大幅扩展后台服务方案，先处理当前实测问题。
4. 构建APK+instrumentation、安装；新增Clash VPN handle断言，实测root共存，再补无root防抢占行为验收。
5. gofmt/test/build；桌面cargo check、vue-tsc；检查netsh路由错误处理，避免隐瞒路由失败。桌面原syc0上不做破坏性实验。
6. CLI `nat --report` 可能把随机STUN诊断socket端点上报成WG端点，需要查源再修；不能让诊断覆盖真实WG监听端点。
7. 更新 `Android/MESH_INTEGRATION_PLAN.md`（旧“仅计划”已落后）、`sys_core/README.md`、`VALIDATION.md`，记录新env、测试CA、Clash限制、各场景证据。
8. 最终报告区分静态/构建、实际设备、桌面GUI未验收、对称NAT人工回退脚本；清理自有短期进程/隧道/容器，或明确留下哪些给用户继续验收。任何Git提交仍先展示diff/验证/说明并等审核。

本次按用户交接请求停止继续实现，没有因token不足把未完成工作标为完成。

## 11. 2026-10-25 接手更新（DSH）

本节为接手后追加，不改上文；静态/构建与设备实测分开记录，细节见 `sys_core/VALIDATION.md`。

- 已完成：`cargo fmt --check` 通过；`cargo test --features upload --offline` 47 项通过（lib 39、桥 5、文件/C ABI 3）；补齐 mesh CIDR 排序单测；JNI 双 ABI 重建（`arm64-v8a` 1,997,760 B、`x86_64` 2,129,608 B，均含 `MeshPlanner_nativePlan`）；`:app:assembleDebug` 与 `:app:assembleDebugAndroidTest` BUILD SUCCESSFUL。
- 设备 OK 两条：`MeshDeviceTest#rootTunnelAndManualNodeSelection` 两轮均 `OK (1 test)`——LAN/API 路径约 20.098 s、云路径（`testMeshViaProxy=true`）约 20.251 s；`172.1.0.254:18080` fixture 返回 `filesync-mesh-fixture` HTTP 200；`expectClash` 下 Clash VPN handle 前后不变。
- Clash 共存发现：①root 独立接口流量被 Clash 默认规则抢走，`MeshController` 增加临时 `to 172.1.0.0/16 lookup filesync pref 1000` ip rule，断开时按 selector 清理，不改 Clash 全局规则；②Clash 系统 HTTP 代理会截获 plain HTTP，组网网段请求需 `NO_PROXY` 客户端（测试用 directClient）。
- 云路径容器观察到 WG 源 `192.168.31.100:61784`（非 Android `192.168.31.182`），丢原始 IP 仍可通信。
- 未验证：无 root 全 mesh 与“防抢占”行为本轮未实测；Windows LAN peer（`172.1.0.4:18082`）本轮未重建临时 WG 接口复测。
- 遗留测试基础设施（沿用第 9 节，未清理）：8992 测试后端、SSH 反向隧道 18992/18993、云 UDP 12000、VM 容器 `filesync-mesh-test-gw` 与 symmetric-nat 容器；清理或保留需用户确认。
- 后端全链路：已重建 `new_server/sync_core/lib/libsync_core.a` 并成功构建 `new_server/syc-file.exe`（CGO_ENABLED=1）；但本机→VM MySQL 连接被环境拦截（connectex EACCES / i/o timeout），未能启动新后端替换 8992，设备实测仍对应 `syc-mesh-test3`。清理了闲置 18991→8991 SSH 隧道与 `172.1.0.4:18082` 孤立 fixture；其余测试基础设施保留。


## 12. NAT完善与Android/Windows复测

后续自动NAT验收入口：sys_core/tests/mesh/NAT-ACCEPTANCE.md。共享planner修复未确认直连抢占中继网段、周期删除探测peer。真实对称NAT中继→可打洞映射直连→再次对称重绑定中继，12次probe全成功，TTL63→64→63。证据sys_core/target/mesh-test/nat-final.jsonl。核心49项测试通过；Android双ABI/APK重建；Clash共存LAN/API、云12000、Windows真实LAN peer三轮均通过；最终桌面Rust检查与CLI测试通过。

CLI原公网IP加本地WG端口上报仍有NAT错误，现要求--observed-wg-endpoint提供实际外部观察值，不再拼接。此条覆盖旧修复描述。

独立Windows测试fs-mesh-test/防火墙/私钥配置/HTTP已清，原syc0保留；Android filesync与优先rule已清，Clash tun0保持；Docker NAT清自有natwg、恢复fixture规则，容器仍保留。未操作Git暂存、分支、提交、推送。

用户追加：Android+Windows，同NAT多设备干扰、端口递增但步长不定时的规律收集与并发打洞。可行性与实现约束已写NAT-ACCEPTANCE.md，尚未实现生产并发预测，不能误报已验收。独立STUN socket不能替代WG映射；每peer单endpoint的wg set不是并发；预测期间必须保留中继。最新Go运行期未切换、无root和桌面GUI等限制仍在。
