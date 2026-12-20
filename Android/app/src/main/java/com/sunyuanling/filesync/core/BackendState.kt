package com.sunyuanling.filesync.core

import android.content.Context
import org.json.JSONObject

/** 通过应用内 IPC 读写偏好和控制后台生命周期，响应不携带登录凭证。 */
internal object BackendState {
    private lateinit var app: Context
    fun init(ctx: Context) { app = ctx.applicationContext }

/** 同步调用后台并检查业务错误。调用会向 input 写入命令名，调用方应为每次请求创建独立对象。 */
    fun call(op: String, input: JSONObject = JSONObject()): JSONObject {
        val result = app.contentResolver.call(DevicePairing.uri(app), "runtime", input.put("op",op).toString(), null)
        val data = JSONObject(requireNotNull(result?.getString("response")))
        check(!data.has("error")) { data.optString("error") }
        return data
    }
}
