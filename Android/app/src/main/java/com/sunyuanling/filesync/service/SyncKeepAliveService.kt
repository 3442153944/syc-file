package com.sunyuanling.filesync.service

import android.app.Service
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.ServiceConnection
import android.os.Binder
import org.json.JSONObject
import com.sunyuanling.filesync.core.ClientCoreProvider
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.TrafficStats
import android.os.Build
import android.os.IBinder
import android.os.SystemClock
import android.util.Log
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import com.example.filesync.data.sync.WebSocketManager
import com.sunyuanling.filesync.AppConfig
import com.sunyuanling.filesync.FileSyncApplication
import com.sunyuanling.filesync.sync.SyncEngine
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.io.File

/** 各模式共用同一个可停止的同步前台服务。 */
class SyncKeepAliveService : Service() {

    companion object {
        private const val TAG = "SyncKeepAlive"
        const val FG_NOTIF_ID = 9002
        const val CHANNEL_ID = "sync_keepalive"
        private var bridge: UiBridge? = null

        private val active = MutableStateFlow(false)
        val running = active.asStateFlow()
        private val scheduled = MutableStateFlow(false)
        val recovery = scheduled.asStateFlow()

        fun start(context: Context) {
            if (!AppConfig.forceKeepAliveEnabled) return
            RootKeepAlive.refresh()
            if (RootKeepAlive.paused.value) return
            if (!RootKeepAlive.sessionActive(context)) RootKeepAlive.setSession(context, true)
            scheduled.value = runCatching { SyncRecoveryJob.schedule(context) }.getOrDefault(false)
            val app = context.applicationContext
            synchronized(this) {
                if (bridge != null && active.value) return
                bridge?.detach()
                val intent = Intent(app, SyncKeepAliveService::class.java)
                try {
                    ContextCompat.startForegroundService(app, intent)
                    val next = UiBridge(app)
                    bridge = next
                    // 只观察已启动的服务，避免绑定本身阻止服务退出。
                    if (!app.bindService(intent, next, 0)) bridge = null
                } catch (e: RuntimeException) {
                    bridge = null
                    Log.w(TAG, "foreground connection unavailable", e)
                }
            }
        }

        fun stop(context: Context, manual: Boolean = false) {
            if (endSession(context, manual)) SyncEngine.stop(context.applicationContext)
        }

/** 从通知栏暂停，保留任务以便下次主界面可见时恢复。 */
        internal fun pauseFromNotification(context: Context) {
            ClientCoreProvider.state(JSONObject().put("op","control").put("active",false).put("paused",true))
            SyncRecoveryJob.cancel(context)
            context.stopService(Intent(context,SyncKeepAliveService::class.java))
        }

        private fun endSession(context: Context, manual: Boolean): Boolean {
            val app = context.applicationContext
            RootKeepAlive.setSession(app, false, manual || RootKeepAlive.paused.value)
            SyncRecoveryJob.cancel(app)
            scheduled.value = false
            synchronized(this) {
                bridge?.detach()
                app.stopService(Intent(app, SyncKeepAliveService::class.java))
            }
            val hidden = !(app as FileSyncApplication).hasVisibleActivity.value
            if (hidden) WebSocketManager.disconnect()
            return manual || hidden
        }

        fun resume(context: Context) {
            if (!AppConfig.forceKeepAliveEnabled) return
            RootKeepAlive.setSession(context, true, paused = false)
            start(context)
            if (AppConfig.autoSyncEnabled) SyncEngine.start(context)
        }

        fun refresh(context: Context) {
            if (RootKeepAlive.sessionActive(context)) scheduled.value = SyncRecoveryJob.schedule(context)
        }
    }

    private class UiBridge(val app: Context) : ServiceConnection {
        override fun onServiceConnected(name: ComponentName, service: IBinder) {
            synchronized(Companion) { if (bridge === this) active.value = true }
        }
        fun detach() {
            synchronized(Companion) {
                if (bridge !== this) return
                bridge = null
                active.value = false
                runCatching { app.unbindService(this) }
            }
        }
        override fun onServiceDisconnected(name: ComponentName) {
            detach()
            if (!RootKeepAlive.refresh()) scheduled.value = false
        }
        override fun onBindingDied(name: ComponentName) = detach()
        override fun onNullBinding(name: ComponentName) = detach()
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val startedAt = System.currentTimeMillis()
    @Volatile
    private var last = SyncStatusSnapshot("私有云后台服务","正在恢复同步","点按打开私有云")
    private val binder = Binder()
    override fun onBind(intent: Intent?): IBinder = binder
    private fun sample(): TrafficSample {
        val uid = android.os.Process.myUid()
        return TrafficSample(SystemClock.elapsedRealtime(), TrafficStats.getUidTxBytes(uid), TrafficStats.getUidRxBytes(uid))
    }

    private fun writeHeartbeat() {
        runCatching {
            File(applicationContext.noBackupFilesDir, "sync_keepalive.heartbeat")
                .writeText(SystemClock.elapsedRealtime().toString())
        }.onFailure { Log.w(TAG, "write heartbeat failed", it) }
    }

/** 先建立前台服务关联，再由独立通知循环和同步循环各自更新状态。 */
    override fun onCreate() {
        super.onCreate()
        SyncNotificationPublisher.ensureChannel(applicationContext)
        writeHeartbeat()
        // 冷启动时存储可能繁忙，先发布前台服务通知。
        if (!enterForeground(last)) { stopSelf(); return }
        ClientCoreProvider.foreground = true
        scope.launch(Dispatchers.IO) {
            val saved = runCatching { ClientCoreProvider.state(JSONObject().put("op","plan")) }.getOrNull()
            saved?.optJSONObject("notice")?.let {
                last = SyncStatusSnapshot("私有云 · 正在恢复","上次状态",it.optString("details"))
                enterForeground(last)
            }
            val first = sample()
            var previous = first
            while (isActive) {
                val status = runCatching { ClientCoreProvider.checkNetwork(applicationContext) }
                    .onFailure { Log.w(TAG,"恢复后台服务失败",it) }.getOrNull()
                if (status?.optBoolean("active",true) == false) { stopSelf(); return@launch }
                val notice = status?.optJSONObject("notice")
                val now = sample()
                val rates = now.rates(previous)
                val totals = now.totals(first)
                previous = now
                val details = notice?.optString("details") ?: "等待后台恢复"
                val mode = if ((status?.optInt("daemon_pid") ?: 0) > 0) "Rust 独立服务" else "标准服务"
                val next = SyncStatusSnapshot(notice?.optString("title") ?: "私有云后台服务",
                    rates, "$rates\n$totals\n$mode · $details")
                last = next
                delay(3000L)
            }
        }
        // 通知更新使用独立的定时协程，不等待网络检查/同步状态查询。
        scope.launch(Dispatchers.IO) {
            var shown = last
            while (isActive) {
                writeHeartbeat()
                delay(2000L)
                val snapshot = last
                if (!SyncNotificationPublisher.visible(applicationContext)) {
                    if (enterForeground(snapshot)) shown = snapshot
                } else if (snapshot != shown) {
                    if (SyncNotificationPublisher.publish(applicationContext, snapshot, startedAt)) shown = snapshot
                }
            }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int) = START_STICKY

    override fun onTimeout(startId: Int, fgsType: Int) {
        Log.w(TAG, "foreground timeout, preserve notification and restart: $fgsType")
        stopForeground(STOP_FOREGROUND_DETACH)
        SyncNotificationPublisher.publish(applicationContext, last, startedAt)
        stopSelf()
    }

    override fun onDestroy() {
        ClientCoreProvider.foreground = false
        scope.cancel()
        CoroutineScope(Dispatchers.IO).launch { ClientCoreProvider.suspendWorker(applicationContext) }
        super.onDestroy()
    }

    private fun enterForeground(status: SyncStatusSnapshot): Boolean {
        val notification = SyncNotificationPublisher.build(this, status, startedAt)
        val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
            ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE else 0
        Log.i(TAG, "startForeground sdk=${Build.VERSION.SDK_INT} type=$type")
        return try {
            ServiceCompat.startForeground(this, FG_NOTIF_ID, notification, type)
            true
        } catch (e: Exception) {
            Log.e(TAG, "startForeground failed: ${e.message}")
            false
        }
    }
}

/** 处理通知栏的显式操作，界面进程退出后仍可执行。 */
class PauseSyncReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val result = goAsync()
        val app = context.applicationContext
        CoroutineScope(Dispatchers.IO).launch {
            try {
                SyncKeepAliveService.pauseFromNotification(app)
            } catch (e: Exception) {
                Log.e("SyncKeepAlive", "暂停同步失败", e)
            } finally {
                result.finish()
            }
        }
    }
}
