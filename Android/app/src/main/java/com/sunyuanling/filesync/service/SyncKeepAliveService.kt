package com.sunyuanling.filesync.service

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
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
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import com.example.filesync.data.sync.WebSocketManager
import com.sunyuanling.filesync.AppConfig
import com.sunyuanling.filesync.FileSyncApplication
import com.sunyuanling.filesync.MainActivity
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
    private var last = SyncStatusSnapshot("私有云后台服务","正在恢复同步","点按打开私有云")
    private val binder = Binder()
    override fun onBind(intent: Intent?): IBinder = binder
    private fun sample(): TrafficSample {
        val uid = android.os.Process.myUid()
        return TrafficSample(SystemClock.elapsedRealtime(), TrafficStats.getUidTxBytes(uid), TrafficStats.getUidRxBytes(uid))
    }

/** 优先满足前台服务的通知时限，再读取后台计划并更新通知内容。 */
    override fun onCreate() {
        super.onCreate()
        ensureChannel()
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
                if (next != last || !notificationVisible()) {
                    if (enterForeground(next)) last = next
                }
                delay(3000L)
            }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int) = START_STICKY

    override fun onTimeout(startId: Int, fgsType: Int) {
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        ClientCoreProvider.foreground = false
        scope.cancel()
        CoroutineScope(Dispatchers.IO).launch { ClientCoreProvider.suspendWorker(applicationContext) }
        super.onDestroy()
    }

    private fun enterForeground(status: SyncStatusSnapshot): Boolean {
        val notification = buildNotification(status)
        val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q)
            ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC else 0
        return try {
            ServiceCompat.startForeground(this, FG_NOTIF_ID, notification, type)
            true
        } catch (e: Exception) {
            Log.e(TAG, "startForeground failed: ${e.message}")
            false
        }
    }

    /** 通知被划走/被系统隐藏时返回 false；通知权限关闭时不再徒劳重发。 */
    private fun notificationVisible(): Boolean {
        val nm = getSystemService(NotificationManager::class.java)
        if (!nm.areNotificationsEnabled()) return true
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val channel = nm.getNotificationChannel(CHANNEL_ID)
            if (channel != null && channel.importance == NotificationManager.IMPORTANCE_NONE) return true
        }
        return runCatching {
            nm.activeNotifications.any { it.id == FG_NOTIF_ID }
        }.getOrDefault(true)
    }

    private fun ensureChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val channel = NotificationChannel(
                CHANNEL_ID, "同步保活", NotificationManager.IMPORTANCE_LOW
            ).apply {
                description = "保持与服务器的同步连接"
                setShowBadge(false)
            }
            getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        }
    }

    private fun buildNotification(status: SyncStatusSnapshot): android.app.Notification {
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        fun open(action: String?, code: Int) = PendingIntent.getActivity(
            this, code, Intent(this, MainActivity::class.java).setAction(action)
                .addFlags(Intent.FLAG_ACTIVITY_REORDER_TO_FRONT or Intent.FLAG_ACTIVITY_SINGLE_TOP), flags
        )
        val stop = PendingIntent.getBroadcast(this, 903, Intent(this, PauseSyncReceiver::class.java), flags)
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(android.R.drawable.stat_notify_sync_noanim)
            .setContentTitle(status.title)
            .setContentText(status.rates)
            .setStyle(NotificationCompat.BigTextStyle().bigText(status.details))
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setWhen(startedAt)
            .setUsesChronometer(true)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .setOnlyAlertOnce(true)
            .setOngoing(true)
            .setAutoCancel(false)
            .setSilent(true)
            .setContentIntent(open(null, 900))
            .addAction(0, "传输列表", open(MainActivity.OPEN_TRANSFERS, 901))
            .addAction(0, "同步设置", open(MainActivity.OPEN_SYNC_SETTINGS, 902))
            .addAction(0, "暂停后台运行", stop)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .build()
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
