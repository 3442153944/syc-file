# Windows 一键构建/部署

四个动作，全部通过仓库根 `deploy.ps1` 或直接调用子脚本：

```powershell
# 一键部署后端（构建 sys_core + Go 后端，保留配置，重启 FileSyncBackend；nginx 已反代）
powershell -NoProfile -File deploy.ps1 -Target backend -Force

# 一键部署 web（默认发布 filesync-desktop\dist 到 E:\fileSynchronization\web）
powershell -NoProfile -File deploy.ps1 -Target web -Build

# 一键打包 Android
powershell -NoProfile -File deploy.ps1 -Target android

# 一键打包 HarmonyOS
powershell -NoProfile -File deploy.ps1 -Target harmony
```

也可以直接调用：

```powershell
powershell -NoProfile -File new_server\deploy-win.ps1 -SkipBuild -ConfigPath D:\config.yaml
powershell -NoProfile -File new_server\deploy-web.ps1 -DistDir filesync-desktop\dist
powershell -NoProfile -File Android\build.ps1 -NativeOnly
powershell -NoProfile -File harmony\build.ps1 -Hap
```

## 后端前置条件

- Go、MinGW gcc、cargo 在 PATH（脚本会自己补 Machine/User PATH 和 `~/.cargo/bin`）。
- 使用可管理服务的 PowerShell。已注册的 NSSM 服务 FileSyncBackend 的 Application 和 AppDirectory 必须与安装目录一致。
- MySQL、Redis 等依赖由本机独立管理。构建 Qt 控制台前请先退出托盘程序，或传 -SkipGui 只更新后端。

## 后端参数

| 参数 | 说明 |
| --- | --- |
| -InstallDir | 默认 E:\fileSynchronization\syc-file-win |
| -Port | 健康检查端口，默认 8991，不改写配置 |
| -SkipBuild | 使用安装目录现有程序 |
| -SkipGui | 跳过 Qt 控制台构建与安装 |
| -ConfigPath | 指定完整 Windows YAML，使用 Go 校验后原样复制。省略时保留现有配置，缺失则中止 |
| -Force / -SkipTools | 兼容旧命令，不强杀进程，不管理外部工具 |

程序在安装目录的独立临时子目录中构建。脚本不改写数据库、路径、supervisor 或隧道配置。
原 -NoSupervisor 等配置生成参数已移除，需要变更时请提供完整配置。
构建完成后停止服务、备份并替换文件、启动服务，核对端口归属及 /v1/ping。
替换或健康检查失败时回滚文件，原先运行中的服务会重新启动。成功部署的旧文件保留在安装目录 backup-* 下。

## web 参数

| 参数 | 说明 |
| --- | --- |
| `-DistDir` | 构建产物目录，默认自动探测 `filesync-desktop\dist` |
| `-WebRoot` | 发布目录，默认 `E:\fileSynchronization\web` |
| `-Build` | 先在 filesync-desktop 执行 `pnpm build` |
| `-Force` | 跳过“目录非空时备份”的提示（仍会备份） |

部署前会备份现有 web 到 `E:\fileSynchronization\backup\web-<时间戳>`，失败自动回滚。

## 说明

- 证书续签/推送由现有 ACME（Windows win-acme / Linux acme.sh）负责，不在本目录脚本内。
- 生产库里有部分历史文件 `original_path` 是 Linux 路径（`/mnt/data/...`），只迁移数据库时这些旧文件的下载/同步会失效；新上传不受影响。
- 域名/nginx 已由宝塔站点配置（`www.sunyuanling.com.conf` 反代 `localhost:8991`），脚本只打印提示，不修改。

## 数据目录

生产数据已迁移到 `F:\file_sync`（uploads/versions/quickshare/share_temp/sync/web 等），数据库里的历史路径也已改写成 `F:/file_sync/...`；显式替换配置时请核对数据目录。
