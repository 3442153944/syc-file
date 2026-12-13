package com.sunyuanling.filesync.service

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.net.TrafficStats
import android.os.SystemClock
import android.os.PowerManager
import com.sunyuanling.filesync.network.NodeFailover
import com.sunyuanling.filesync.sync.SyncMappingStore
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import com.example.filesync.data.sync.WebSocketManager
import com.example.filesync.data.sync.WsState
import com.sunyuanling.filesync.AppConfig
import com.sunyuanling.filesync.MainActivity
import com.sunyuanling.filesync.FileSyncApplication
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import com.sunyuanling.filesync.network.Request
import com.sunyuanling.filesync.sync.SyncEngine
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

/** 用户开启的实时连接。系统限制前台服务时由 SyncRecoveryJob 补同步。 */
class SyncKeepAliveService : Service() {

    companion object {
        const val FG_NOTIF_ID = 9002
        private const val STOP_SESSION = "com.sunyuanling.filesync.STOP_SYNC_SESSION"
        const val CHANNEL_ID = "sync_keepalive"
        private const val CHECK_INTERVAL_MS = 30_000L

        private val active = MutableStateFlow(false)
        val running = active.asStateFlow()
        private val scheduled = MutableStateFlow(false)
        val recovery = scheduled.asStateFlow()

        fun start(context: Context) {
            if (!AppConfig.forceKeepAliveEnabled) return
            scheduled.value = runCatching { SyncRecoveryJob.schedule(context) }.getOrDefault(false)
            if (active.value) return
            try {
                ContextCompat.startForegroundService(context, Intent(context, SyncKeepAliveService::class.java))
            } catch (_: IllegalStateException) {
                // 系统拒绝从后台启动时保留系统任务，等下次页面可见再尝试。
            } catch (_: SecurityException) {
                // 权限变化时同样降级。
            }
        }

        fun stop(context: Context) {
            SyncRecoveryJob.cancel(context)
            scheduled.value = false
            context.stopService(Intent(context, SyncKeepAliveService::class.java))
        }
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    private val startedAt = System.currentTimeMillis()
    private val first = sample()
    private var previous = first
    private var last: SyncStatusSnapshot? = null

    private fun sample(): TrafficSample {
        val uid = android.os.Process.myUid()
        return TrafficSample(SystemClock.elapsedRealtime(), TrafficStats.getUidTxBytes(uid), TrafficStats.getUidRxBytes(uid))
    }

    private fun snapshot(): SyncStatusSnapshot {
        val now = sample()
        val node = NodeFailover.status.value.nodes.firstOrNull { it.id == AppConfig.getBaseUrl() && it.reachable }
        val mapping = SyncMappingStore.mappings.value.values.any { it.enabled && it.localPath.isNotBlank() }
        val status = syncStatus(WebSocketManager.connectionState.value, node?.latency_ms,
            AppConfig.autoSyncEnabled, SyncEngine.running.value, AppConfig.syncOnWifiOnly, SyncEngine.networkAllowed(),
            mapping, scheduled.value, now.rates(previous), now.totals(first))
        previous = now
        return status
    }

    override fun onCreate() {
        super.onCreate()
        ensureChannel()
        val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q)
            ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC else 0
        try {
            ServiceCompat.startForeground(this, FG_NOTIF_ID, buildNotification(snapshot()), type)
        } catch (_: IllegalStateException) {
            stopSelf()
            return
        } catch (_: SecurityException) {
            stopSelf()
            return
        }
        active.value = true

        // 只读系统 UID 计数，不发测速请求。锁屏时降低刷新频率，相同内容不重复发送。
        val power = getSystemService(PowerManager::class.java)
        scope.launch(Dispatchers.Main.immediate) {
            while (isActive) {
                delay(if (power.isInteractive) 2000L else 15000L)
                val current = snapshot()
                if (current != last && active.value) {
                    getSystemService(NotificationManager::class.java).notify(FG_NOTIF_ID, buildNotification(current))
                    last = current
                }
            }
        }

        // 守护循环：掉线且有 token 就重连
        scope.launch {
            while (isActive) {
                if (!AppConfig.forceKeepAliveEnabled || !Request.hasToken()) {
                    stopSelf()
                    return@launch
                }
                if (!WebSocketManager.isConnected() &&
                    WebSocketManager.getConnectionState() !is WsState.Connecting
                ) {
                    WebSocketManager.connect(applicationContext)
                }
                delay(CHECK_INTERVAL_MS)
            }
        }

        // 保活的意义就是后台也能同步：确保同步引擎在跑（幂等）
        scope.launch {
            if (AppConfig.autoSyncEnabled && Request.hasToken()) {
                SyncEngine.start(applicationContext)
            }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == STOP_SESSION) {
            // 只停止本次后台连接，保留用户偏好；下次打开应用时重新启用。
            active.value = false
            scheduled.value = false
            SyncRecoveryJob.cancel(this)
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
            return START_NOT_STICKY
        }
        if (active.value && AppConfig.forceKeepAliveEnabled) return START_STICKY
        stopSelf()
        return START_NOT_STICKY
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        active.value = false
        if (!(application as FileSyncApplication).hasVisibleActivity.value) {
            WebSocketManager.disconnect()
            SyncEngine.stop()
        }
        scope.cancel()
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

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
        val stop = PendingIntent.getService(this, 903, Intent(this, SyncKeepAliveService::class.java)
            .setAction(STOP_SESSION), flags)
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
            .setSilent(true)
            .setContentIntent(open(null, 900))
            .addAction(0, "传输列表", open(MainActivity.OPEN_TRANSFERS, 901))
            .addAction(0, "同步设置", open(MainActivity.OPEN_SYNC_SETTINGS, 902))
            .addAction(0, "停止本次保活", stop)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .build()
    }
}
