package com.sunyuanling.filesync.service

import android.content.Context
import android.util.Log
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.io.File

/** 应用自己的暂停开关。只清理旧版开关，不再创建外部守护标志。 */
object RootKeepAlive {
    private val stopped = MutableStateFlow(false)
    val paused = stopped.asStateFlow()
    private fun prefs(context: Context) = context.getSharedPreferences("sync_keepalive", Context.MODE_PRIVATE)

    fun init(context: Context) {
        val prefs = prefs(context)
        stopped.value = prefs.getBoolean("paused_by_user", false)
        val flag = File(context.filesDir, "root_keepalive.on")
        if (flag.exists() && !flag.delete()) Log.w("SyncSession", "旧模块标记清理失败")
        if (prefs.contains("root_guard")) prefs.edit().remove("root_guard").apply()
    }

    fun sessionActive(context: Context) = !stopped.value && prefs(context).getBoolean("session_active", false)

    fun setSession(context: Context, active: Boolean, paused: Boolean = stopped.value) {
        stopped.value = paused
        prefs(context).edit().putBoolean("paused_by_user", paused)
            .putBoolean("session_active", active && !paused).apply()
    }
}
