# FileSync 后台设置

在 KernelSU 的模块页点「操作」可打开 FileSync 正式版的后台设置。模块没有启动脚本，不轮询、不申请电池豁免。同步由 Android 应用管理，卸载本模块不影响同步。

## 从旧版迁移

本模块使用新 ID filesync_settings，不会覆盖旧的 filesync_keepalive。如果装过旧版，请在 KernelSU 卸载旧模块并重启。旧版曾修改的系统配置需单独核对。请勿安装 build 下遗留的 keepalive ZIP。

## 打包

Android 构建任务 :app:packageFileSyncSettings 将 module.prop 和 action.sh 打入 APK 内的 FileSync-Settings.zip。可在后台设置中导出，或用 build.ps1 单独打包至 Android/build。两者只包含上述两个文件。
