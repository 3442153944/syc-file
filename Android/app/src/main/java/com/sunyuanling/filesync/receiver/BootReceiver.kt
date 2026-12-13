package com.sunyuanling.filesync.receiver

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import com.sunyuanling.filesync.AppConfig
import com.sunyuanling.filesync.service.RootKeepAlive
import com.sunyuanling.filesync.service.SyncKeepAliveService

/** 恢复用户开启且未主动停止的同步会话。 */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (intent.action) {
            Intent.ACTION_BOOT_COMPLETED, Intent.ACTION_MY_PACKAGE_REPLACED -> Unit
            else -> return
        }
        if (!AppConfig.forceKeepAliveEnabled) return
        if (!RootKeepAlive.sessionActive(context)) return
        // Android 15 起开机广播不能启动 dataSync，交给系统补同步。
        if (android.os.Build.VERSION.SDK_INT >= 35 && intent.action == Intent.ACTION_BOOT_COMPLETED) {
            runCatching { com.sunyuanling.filesync.service.SyncRecoveryJob.schedule(context) }
        } else SyncKeepAliveService.start(context)
    }
}
