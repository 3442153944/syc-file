package com.sunyuanling.filesync.service

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import android.util.Log
import androidx.core.app.NotificationCompat
import com.sunyuanling.filesync.MainActivity

/**
 * 同步通知的独立发布入口。
 *
 * 通知内容由 NotificationManager 单独更新，不依赖同步网络请求完成；前台服务只负责在启动时
 * 把同一通知 ID 注册为前台服务通知。服务被动退出时由服务调用 STOP_FOREGROUND_DETACH 保留通知，
 * Root supervisor / 系统恢复重新建立前台关联后再接管更新。
 */
internal object SyncNotificationPublisher {
    private const val TAG = "SyncNotificationPublisher"

    fun ensureChannel(context: Context) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val channel = NotificationChannel(
                SyncKeepAliveService.CHANNEL_ID, "同步保活", NotificationManager.IMPORTANCE_LOW
            ).apply {
                description = "保持与服务器的同步连接"
                setShowBadge(false)
            }
            context.getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        }
    }

    fun build(context: Context, status: SyncStatusSnapshot, startedAt: Long): Notification {
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        fun open(action: String?, code: Int) = PendingIntent.getActivity(
            context, code, Intent(context, MainActivity::class.java).setAction(action)
                .addFlags(Intent.FLAG_ACTIVITY_REORDER_TO_FRONT or Intent.FLAG_ACTIVITY_SINGLE_TOP), flags
        )
        val stop = PendingIntent.getBroadcast(
            context, 903, Intent(context, PauseSyncReceiver::class.java), flags
        )
        return NotificationCompat.Builder(context, SyncKeepAliveService.CHANNEL_ID)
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

    /** 独立更新通知，不改变服务的前台状态；通知权限关闭时 NotificationManager 会静默忽略。 */
    fun publish(context: Context, status: SyncStatusSnapshot, startedAt: Long): Boolean {
        return try {
            context.getSystemService(NotificationManager::class.java)
                .notify(SyncKeepAliveService.FG_NOTIF_ID, build(context, status, startedAt))
            true
        } catch (e: Exception) {
            Log.w(TAG, "publish notification failed", e)
            false
        }
    }

    /** 通知被移除或隐藏时返回 false；通知权限/渠道关闭时返回 true，避免无意义地反复补发。 */
    fun visible(context: Context): Boolean {
        val nm = context.getSystemService(NotificationManager::class.java)
        if (!nm.areNotificationsEnabled()) return true
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val channel = nm.getNotificationChannel(SyncKeepAliveService.CHANNEL_ID)
            if (channel != null && channel.importance == NotificationManager.IMPORTANCE_NONE) return true
        }
        return runCatching {
            nm.activeNotifications.any { it.id == SyncKeepAliveService.FG_NOTIF_ID }
        }.getOrDefault(true)
    }
}
