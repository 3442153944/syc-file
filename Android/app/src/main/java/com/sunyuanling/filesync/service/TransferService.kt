package com.sunyuanling.filesync.service

import android.app.*
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import com.sunyuanling.filesync.MainActivity
import com.sunyuanling.filesync.core.ClientCoreProvider
import kotlinx.coroutines.*
import org.json.JSONObject

/** 传输通知独立于自动同步及界面进程，运行状态和恢复决策来自 Rust 队列。 */
class TransferService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var monitor: Job? = null
    private val notifications by lazy { getSystemService(NotificationManager::class.java) }
    private val channel = "filesync_transfers"
    private val notificationId = 18437

    override fun onBind(intent: Intent?): IBinder? = null

    private fun notice(message: String): Notification {
        val open = Intent(this, MainActivity::class.java).setAction(MainActivity.OPEN_TRANSFERS)
            .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        return NotificationCompat.Builder(this, channel)
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setContentTitle("私有云 · 文件传输")
            .setContentText(message)
            .setContentIntent(PendingIntent.getActivity(this, notificationId, open,
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
            .setOngoing(true).setOnlyAlertOnce(true).build()
    }

    override fun onCreate() {
        super.onCreate()
        notifications.createNotificationChannel(NotificationChannel(channel, "后台文件传输", NotificationManager.IMPORTANCE_LOW))
        if (Build.VERSION.SDK_INT >= 34) startForeground(notificationId, notice("正在读取传输队列"),
            ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
        else startForeground(notificationId, notice("正在读取传输队列"))
    }

    /** 仅在队列无可执行任务时退出。旧轮询不能停止刚接到新命令的服务实例。 */
    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        monitor?.cancel()
        monitor = scope.launch {
            var restore = true
            var previous = ""
            while (isActive) {
                val message = try {
                    if (restore) {
                        ClientCoreProvider.transfer(JSONObject().put("op", "transfer_restore"))
                        restore = false
                    }
                    val state = ClientCoreProvider.transfer(JSONObject().put("op", "transfer_status"))
                    val active = state.getInt("running")
                    val waiting = state.getInt("queued")
                    if (active + waiting == 0) {
                        stopSelfResult(startId)
                        return@launch
                    }
                    "正在传输 $active 项，等待 $waiting 项"
                } catch (e: Exception) {
                    "队列暂时不可用，正在重试"
                }
                val missing = notifications.areNotificationsEnabled() &&
                    notifications.getNotificationChannel(channel)?.importance != NotificationManager.IMPORTANCE_NONE &&
                    notifications.activeNotifications.none { it.id == notificationId }
                if ((message != previous || missing) && isActive) {
                    notifications.notify(notificationId, notice(message))
                    previous = message
                }
                delay(1000)
            }
        }
        return START_STICKY
    }

    /** 系统收回前台服务时间额度时释放通知，未完成任务由 Rust 的持久化队列保留。 */
    override fun onTimeout(startId: Int, fgsType: Int) {
        monitor?.cancel()
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }
}
