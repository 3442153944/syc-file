package com.sunyuanling.filesync.service

import android.content.Context
import android.os.PowerManager

object SyncPowerPolicy {
    fun exempt(context: Context) = context.getSystemService(PowerManager::class.java)
        .isIgnoringBatteryOptimizations(context.packageName)
}
