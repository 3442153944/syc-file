package com.sunyuanling.filesync.share

import com.sunyuanling.filesync.core.TransferBackend
import com.sunyuanling.filesync.network.Request
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject

/** 只转换后台任务协议，不持有登录令牌或发起 HTTP。 */
internal object ShareTransport {
    suspend fun submit(task: ShareTask) = withContext(Dispatchers.IO) {
        TransferBackend.call("transfer_add", JSONObject()
            .put("kind", "quick").put("base", task.base).put("id", task.id).put("name", task.name)
            .put("path", task.path).put("total", task.size)
            .put("extra", JSONObject().put("owner", task.owner).put("realm", task.realm)))
    }

    suspend fun control(op: String, id: String) = withContext(Dispatchers.IO) {
        TransferBackend.call(op, JSONObject().put("id", id))
    }

    suspend fun history(page: Int): SharePage = withContext(Dispatchers.IO) {
        val data = TransferBackend.call("quick_list", JSONObject().put("extra", JSONObject().put("page", page)))
        Request.json.decodeFromString<SharePage>(data.toString())
    }

    suspend fun revoke(code: String) = withContext(Dispatchers.IO) {
        TransferBackend.call("quick_revoke", JSONObject().put("extra", JSONObject().put("share_code", code)))
    }

    fun snapshot(row: JSONObject): ShareTask? {
        if (row.optString("kind") != "quick") return null
        val extra = row.optJSONObject("extra") ?: return null
        val phase = when (row.optString("state")) {
            "queued" -> "等待"
            "running" -> "上传中"
            "paused" -> "已暂停"
            "failed" -> "失败"
            "completed" -> "已完成"
            "cancelled" -> "已取消"
            else -> return null
        }
        val link = row.optJSONObject("result")?.takeIf { phase == "已完成" }?.let {
            Request.json.decodeFromString<ShareLink>(it.toString())
        }
        return ShareTask(row.getString("id"), row.getString("name"), row.optString("path"),
            row.optLong("total"), extra.getLong("owner"), row.optString("base", extra.getString("realm")),
            extra.getString("realm"), state = phase, sent = row.optLong("done"),
            error = row.optString("error"), result = link)
    }
}
