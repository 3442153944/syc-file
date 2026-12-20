package com.sunyuanling.filesync.service

import com.sunyuanling.filesync.core.BackendState
import org.json.JSONObject
import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow

/** 此处只供界面展示，持久化的运行和暂停状态由原生服务管理。 */
object RootKeepAlive {
    private val stopped = MutableStateFlow(false)
    val paused = stopped.asStateFlow()
    fun init(context: Context) { refresh() }
    fun refresh(): Boolean {
        val plan = BackendState.call("plan")
        stopped.value = plan.optBoolean("paused")
        return plan.optBoolean("active")
    }
    fun sessionActive(context: Context) = refresh()
    fun setSession(context: Context, active: Boolean, paused: Boolean = stopped.value) {
        stopped.value = BackendState.call("control",JSONObject().put("active",active)
            .put("paused",paused)).optBoolean("paused")
    }
}
