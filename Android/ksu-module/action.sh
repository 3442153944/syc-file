#!/system/bin/sh
# 只在用户点操作时打开正式版设置，不授予应用任何权限。
am start -n com.sunyuanling.filesync/.MainActivity -a com.sunyuanling.filesync.OPEN_SYNC_SETTINGS || {
    echo '请安装 FileSync 正式版后重试'
    exit 1
}
