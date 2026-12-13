package com.sunyuanling.filesync.service

import android.content.Context

internal enum class BackgroundMode(val label: String) {
    STANDARD("标准模式"), ROOT("Root 增强"), EXTERNAL("KernelSU 设置");

    fun notice(exempt: Boolean): String = when (this) {
        STANDARD -> ""
        ROOT -> if (exempt) "Root 增强 · 电池已豁免" else "电池豁免失效 · 标准运行"
        EXTERNAL -> "标准服务 · KernelSU 手动设置"
    }

    companion object {
        private const val KEY = "background_mode"
        const val MANAGER = "me.weishu.kernelsu"
        private fun prefs(context: Context) = context.getSharedPreferences("sync_power", Context.MODE_PRIVATE)

        fun resolve(value: String?, owned: Boolean): BackgroundMode =
            entries.firstOrNull { it.name == value }
                ?: if (value == null && owned) ROOT else STANDARD

        fun read(context: Context) = resolve(prefs(context).getString(KEY, null), SyncPowerPolicy.managed(context))

        suspend fun save(context: Context, mode: BackgroundMode): Boolean {
            val previous = read(context)
            val wasManaged = SyncPowerPolicy.managed(context)
            val wantRoot = mode == ROOT
            if (!SyncPowerPolicy.change(context, wantRoot)) return false
            if (prefs(context).edit().putString(KEY, mode.name).commit()) return true
            prefs(context).edit().putString(KEY, previous.name).apply()
            if (wasManaged != SyncPowerPolicy.managed(context)) SyncPowerPolicy.change(context, wasManaged)
            return false
        }
    }
}
