package com.sunyuanling.filesync.core

import android.content.Context
import android.content.Intent
import androidx.core.content.ContextCompat
import com.sunyuanling.filesync.AppConfig
import com.sunyuanling.filesync.network.Request
import com.sunyuanling.filesync.service.TransferService
import com.sunyuanling.filesync.ui.viewModel.user.UserStore
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONObject

/** 界面侧传输适配器。只传命令、观察快照，传输生命周期由独立进程中的 Rust 管理。 */
object TransferBackend {
    private lateinit var app: Context
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val snapshots = MutableStateFlow<List<JSONObject>>(emptyList())
    /** 最近一次完整快照。调用者只读，禁止修改共享对象。 */
    val tasks: StateFlow<List<JSONObject>> = snapshots.asStateFlow()
    private val worker = MutableStateFlow(0)
    /** 仅发布通过套接字握手的实际进程号。无法连接或回退到普通执行器时为零。 */
    val independentPid: StateFlow<Int> = worker.asStateFlow()
    @Volatile private var dirty = true

    /** 首次打开和进程重建时尝试恢复队列。没有活动任务时降低轮询频率。 */
    fun init(context: Context) {
        app = context.applicationContext
        scope.launch {
            var last = ""
            var idle = 0
            while (isActive) {
                if (dirty || idle <= 0) {
                    dirty = false
                    runCatching {
                        val rows = readPages()
                        val signature = rows.toString()
                        if (signature != last || rows.size != snapshots.value.size) {
                            last = signature
                            snapshots.value = rows
                        }
                        idle = if (rows.any { it.optString("state") in activeStates }) 0 else 12
                    }.onFailure { idle = 3 }
                }
                delay(500)
                idle--
            }
        }
    }

    /** 已排队任务在系统回收服务后可由用户再次打开界面恢复。 */
    fun restore() {
        scope.launch {
            runCatching {
                val status = ipc("transfer_status", JSONObject().put("refresh_host", true))
                if (status.optInt("running") + status.optInt("queued") > 0) startService()
                dirty = true
            }
        }
    }

    private val activeStates = setOf("queued", "running")

    private fun startService() {
        ContextCompat.startForegroundService(app, Intent(app, TransferService::class.java))
    }

    /** 当前账号尚未验证时不允许列出其他用户的任务。 */
    private fun owner(): JSONObject? {
        val account = UserStore.current?.id ?: return null
        return JSONObject().put("account", account.toString())
            .put("server_id", AppConfig.getConfiguredBaseUrl()).put("device", Request.deviceId())
    }

    /** 所有分页读取成功后才交付，避免将 IPC 截断误判为任务被删除。 */
    private fun readPages(): List<JSONObject> {
        val filter = owner() ?: return emptyList()
        val rows = linkedMapOf<String, JSONObject>()
        var offset = 0
        do {
            val page = ipc("transfer_list", filter.put("offset", offset))
            val list = page.getJSONArray("tasks")
            for (i in 0 until list.length()) {
                val task = list.getJSONObject(i)
                rows[task.getString("id")] = task
            }
            val next = page.optInt("next", -1)
            if (next <= offset) break
            offset = next
        } while (true)
        return if (filter.optString("account") == UserStore.current?.id?.toString() &&
            filter.optString("server_id") == AppConfig.getConfiguredBaseUrl()) rows.values.toList() else emptyList()
    }

    /** 仅新请求携带当前会话。请求期间发生服务器切换时拒绝向新地址发送旧令牌。 */
    private suspend fun attachSession(input: JSONObject) {
        val base = AppConfig.getBaseUrl()
        val server = AppConfig.getConfiguredBaseUrl()
        val (user, token) = Request.syncSession() ?: error("请先登录")
        check(base == AppConfig.getBaseUrl() && server == AppConfig.getConfiguredBaseUrl()) { "服务器已切换" }
        check(input.optString("base").let { it.isBlank() || it == base }) { "传输服务器不匹配" }
        input.put("base", base).put("server_id", server).put("device", Request.deviceId())
            .put("token", token).put("paired_user", user).put("use_saved_nodes", true)
        val account = UserStore.current?.id?.toString()
            ?: com.sunyuanling.filesync.share.QuickShareController.account().toString()
        check(base == AppConfig.getBaseUrl() && server == AppConfig.getConfiguredBaseUrl()) { "服务器已切换" }
        input.put("account", account)
            .put("max_uploads", AppConfig.maxConcurrentUploads.coerceIn(1, 8))
            .put("max_downloads", AppConfig.maxConcurrentDownloads.coerceIn(1, 8))
    }

    /** 阻塞式 Binder 调用，只允许在工作线程使用。返回成功意味着后台已接受命令。 */
    fun call(op: String, input: JSONObject = JSONObject()): JSONObject {
        val request = JSONObject(input.toString())
        if (op in setOf("transfer_add", "transfer_retry", "transfer_resume", "quick_list", "quick_revoke")) {
            runBlocking(Dispatchers.IO) { attachSession(request) }
        }
        if (op in setOf("transfer_list", "transfer_cancel", "transfer_pause", "transfer_remove")) {
            val filter = owner() ?: error("请先登录")
            filter.keys().forEach { request.put(it, filter.get(it)) }
        }
        val result = ipc(op, request)
        if (op in setOf("transfer_add", "transfer_resume", "transfer_retry", "transfer_restore")) {
            runCatching { startService() }
        }
        if (op == "transfer_logout") snapshots.value = emptyList()
        dirty = true
        return result
    }

    private fun ipc(op: String, request: JSONObject): JSONObject {
        val result = app.contentResolver.call(DevicePairing.uri(app), "transfer", request.put("op", op).toString(), null)
        val data = JSONObject(requireNotNull(result?.getString("response")))
        worker.value = data.optInt("daemon_pid")
        check(!data.has("error")) { data.optString("error") }
        return data
    }
}
