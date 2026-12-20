package com.sunyuanling.filesync.receiver

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import com.sunyuanling.filesync.service.SyncKeepAliveService

/** 恢复用户开启且未主动停止的同步会话。 */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (intent.action) {
            Intent.ACTION_BOOT_COMPLETED, Intent.ACTION_MY_PACKAGE_REPLACED -> Unit
            else -> return
        }
        // 升级后旧可执行文件已失效。独立宿主与通知分别恢复，不能因没有自动同步映射就丢掉手动队列。
        val pending = goAsync()
        val app = context.applicationContext
        val boot = intent.action == Intent.ACTION_BOOT_COMPLETED
        kotlin.concurrent.thread(name = "FileSyncRestore") {
            try {
                val provider = com.sunyuanling.filesync.core.ClientCoreProvider
                val plan = provider.state(org.json.JSONObject().put("op","plan"))
                val canNotify = !boot || android.os.Build.VERSION.SDK_INT < 35
                if (plan.optBoolean("active")) {
                    com.sunyuanling.filesync.service.SyncRecoveryJob.schedule(app,plan)
                    if (canNotify) runCatching {
                        androidx.core.content.ContextCompat.startForegroundService(app,Intent(app,SyncKeepAliveService::class.java))
                    }
                    if (plan.optBoolean("ready")) runCatching { provider.checkNetwork(app) }
                }
                val queue = provider.transfer(org.json.JSONObject().put("op","transfer_status"))
                if (canNotify && queue.optInt("running") + queue.optInt("queued") > 0) {
                    androidx.core.content.ContextCompat.startForegroundService(app,
                        Intent(app,com.sunyuanling.filesync.service.TransferService::class.java))
                }
            } catch (e: Exception) {
                android.util.Log.w("FileSyncRestore","等待下一次后台恢复",e)
            } finally {
                pending.finish()
            }
        }
    }
}
