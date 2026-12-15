package com.sunyuanling.filesync.service

import android.content.Context
import android.os.PowerManager
import com.sunyuanling.filesync.util.RootHelper
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** 仅在用户点保存时申请权限。只撤销本应用自己添加的电池优化豁免。 */
object SyncPowerPolicy {
    private const val OWNED = "added_by_filesync"
    private fun prefs(context: Context) = context.getSharedPreferences("sync_power", Context.MODE_PRIVATE)
    fun managed(context: Context) = prefs(context).getBoolean(OWNED, false)
    fun exempt(context: Context) = context.getSystemService(PowerManager::class.java)
        .isIgnoringBatteryOptimizations(context.packageName)

    suspend fun change(context: Context, enable: Boolean): Boolean = withContext(Dispatchers.IO) {
        val owned = managed(context)
        if (!enable && !owned) return@withContext true
        // 用户手动加入过白名单（不是本应用添加的）也算成功：只借用，不接管，
        // 关闭 Root 模式时不能把用户自己的豁免撤掉。
        if (enable && exempt(context)) return@withContext true
        if (exempt(context) != enable) {
            val pkg = context.packageName
            if (pkg != "com.sunyuanling.filesync" && pkg != "com.sunyuanling.filesync.meshtest") return@withContext false
            val op = if (enable) "+" else "-"
            val result = RootHelper.executeRootCommand("cmd deviceidle whitelist $op$pkg")
            if (result.isFailure || exempt(context) != enable) return@withContext false
        }
        prefs(context).edit().putBoolean(OWNED, enable).commit()
    }
}
