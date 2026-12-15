package com.sunyuanling.filesync.service

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.TrafficStats
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.os.SystemClock
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import com.example.filesync.data.sync.WebSocketManager
import com.example.filesync.data.sync.WsState
import com.sunyuanling.filesync.AppConfig
import com.sunyuanling.filesync.FileSyncApplication
import com.sunyuanling.filesync.MainActivity
import com.sunyuanling.filesync.network.NodeFailover
import com.sunyuanling.filesync.network.Request
import com.sunyuanling.filesync.sync.SyncEngine
import com.sunyuanling.filesync.sync.SyncMappingStore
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
        private const val STOP_SESSION = "com.sunyuanling.filesync.STOP_SYNC_SESSION"
        private const val REFRESH = "com.sunyuanling.filesync.REFRESH_SYNC_SESSION"
        private const val CHECK_INTERVAL_MS = 30_000L

        private val active = MutableStateFlow(false)
        val running = active.asStateFlow()
        private val scheduled = MutableStateFlow(false)
        val recovery = scheduled.asStateFlow()

        fun start(context: Context) {
            if (!AppConfig.forceKeepAliveEnabled) return
            if (RootKeepAlive.paused.value) return
            if (!RootKeepAlive.sessionActive(context)) RootKeepAlive.setSession(context, true)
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

        fun stop(context: Context, manual: Boolean = false) {
            RootKeepAlive.setSession(context, false, manual || RootKeepAlive.paused.value)
            SyncRecoveryJob.cancel(context)
            scheduled.value = false
            context.stopService(Intent(context, SyncKeepAliveService::class.java))
        }

        fun resume(context: Context) {
            if (!AppConfig.forceKeepAliveEnabled) return
            RootKeepAlive.setSession(context, true, paused = false)
            start(context)
        }

        /** 保存设置后刷新通知。 */
        fun refresh(context: Context) {
            if (!running.value || !RootKeepAlive.sessionActive(context)) return
            runCatching {
                context.startService(Intent(context, SyncKeepAliveService::class.java).setAction(REFRESH))
            }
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
        val status = syncStatus(
            WebSocketManager.connectionState.value, node?.latency_ms,
            AppConfig.autoSyncEnabled, SyncEngine.running.value, AppConfig.syncOnWifiOnly, SyncEngine.networkAllowed(),
            mapping, scheduled.value, now.rates(previous), now.totals(first), BackgroundMode.read(this).let { mode ->
                mode.notice(mode == BackgroundMode.ROOT && SyncPowerPolicy.exempt(this))
            }
        )
        previous = now
        return status
    }

    override fun onCreate() {
        super.onCreate()
        ensureChannel()
        if (!AppConfig.forceKeepAliveEnabled || !RootKeepAlive.sessionActive(this)) {
            stopSelf()
            return
        }
        scheduled.value = runCatching { SyncRecoveryJob.schedule(this) }.getOrDefault(false)
        if (!enterForeground(snapshot())) {
            stopSelf()
            return
        }
        active.value = true

        // 状态 / 通知：内容变化才刷新；通知被系统或用户划掉时用 startForeground 恢复。
        val power = getSystemService(PowerManager::class.java)
        scope.launch(Dispatchers.Main.immediate) {
            while (isActive) {
                delay(if (power.isInteractive) 2000L else 15000L)
                if (!active.value) continue
                val current = snapshot()
                if (current != last || !notificationVisible()) {
                    if (enterForeground(current)) last = current
                }
            }
        }

        // 登录状态失效后结束会话。
        scope.launch {
            while (isActive) {
                if (!AppConfig.forceKeepAliveEnabled || !Request.hasToken()) {
                    RootKeepAlive.setSession(applicationContext, false)
                    SyncRecoveryJob.cancel(applicationContext)
                    scheduled.value = false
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
        when (intent?.action) {
            STOP_SESSION -> {
                // 显式关闭：暂停服务和补同步，直到用户恢复。
                RootKeepAlive.setSession(this, false, paused = true)
                active.value = false
                scheduled.value = false
                SyncRecoveryJob.cancel(this)
                stopForeground(STOP_FOREGROUND_REMOVE)
                stopSelf()
                return START_NOT_STICKY
            }
            REFRESH -> {
                if (!active.value || !AppConfig.forceKeepAliveEnabled ||
                    !RootKeepAlive.sessionActive(this)
                ) {
                    return START_STICKY
                }
                if (!enterForeground(snapshot())) Log.w(TAG, "foreground refresh failed")
                return START_STICKY
            }
        }
        if (!AppConfig.forceKeepAliveEnabled || !RootKeepAlive.sessionActive(this)) {
            stopSelf()
            return START_NOT_STICKY
        }
        return START_STICKY
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        Log.w(TAG, "foreground service timeout: type=$fgsType")
        // 超时不等于用户暂停，保留系统补同步。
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
