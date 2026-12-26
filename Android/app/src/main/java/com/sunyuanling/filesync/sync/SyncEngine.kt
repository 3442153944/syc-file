package com.sunyuanling.filesync.sync

import android.content.ContentProviderClient
import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import com.example.filesync.data.sync.WebSocketManager
import com.sunyuanling.filesync.AppConfig
import com.sunyuanling.filesync.api.sync.SyncFolderInfo
import com.sunyuanling.filesync.core.DevicePairing
import com.sunyuanling.filesync.network.Request
import com.sunyuanling.filesync.service.RootKeepAlive
import com.sunyuanling.filesync.util.TransferPathStore
import kotlinx.coroutines.*
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.json.JSONArray
import org.json.JSONObject

/** Android 提供生命周期、网络策略、凭证与设备信息。
 * 目录监听、调度、文件比对和读写由 Rust 后台执行。 */
object SyncEngine {
    private val active = MutableStateFlow(false)
    private val pid = MutableStateFlow(0)
    val daemonPid = pid.asStateFlow()
    val running = active.asStateFlow()
    private val activity = MutableStateFlow("未启动")
    val lastActivity = activity.asStateFlow()
    private val currentFolder = MutableStateFlow<SyncFolderInfo?>(null)
    val folder = currentFolder.asStateFlow()
    private val owner = Mutex()
    @Volatile private var appContext: Context? = null
    @Volatile private var events: Channel<Unit>? = null
    private var job: Job? = null
    private val io = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    @Synchronized
    fun start(context: Context) {
        if (active.value || !AppConfig.autoSyncEnabled || RootKeepAlive.paused.value) return
        val ctx = context.applicationContext
        appContext = ctx
        val queue = Channel<Unit>(Channel.CONFLATED)
        events = queue
        active.value = true
        job = io.launch {
            owner.withLock {
                SyncMappingStore.load()
                while (isActive) {
                    try {
                        session(ctx, queue)
                    } catch (e: CancellationException) {
                        throw e
                    } catch (_: Exception) {
                        activity.value = "同步进程暂不可用，等待重连"
                    }
                    delay(3000)
                }
            }
        }
    }

    @Synchronized
    fun stop(context: Context? = null) {
        val ctx = context?.applicationContext ?: appContext
        cancelSession()
        if (ctx != null && !RootKeepAlive.paused.value) io.launch {
            runCatching { stopHost(ctx) }.onFailure { android.util.Log.e("SyncEngine", "停止服务失败", it) }
        }
    }

    suspend fun stopAndWait(context: Context) {
        cancelSession()
        withContext(Dispatchers.IO) { stopHost(context.applicationContext) }
    }

    private suspend fun stopHost(context: Context) = owner.withLock {
        if (!active.value) {
            context.contentResolver.acquireUnstableContentProviderClient(DevicePairing.uri(context))?.use {
                invoke(it, JSONObject().put("op","stop"))
            }
        }
    }

    @Synchronized
    private fun cancelSession() {
        pid.value = 0
        job?.cancel()
        job = null
        events = null
        active.value = false
        currentFolder.value = null
        activity.value = "同步已停止"
    }

    fun onMappingsChanged(clearedFolderId: Long? = null) = triggerCatchUp()
    fun triggerCatchUp() { events?.trySend(Unit) }
    fun forceAlign() {
        val ctx = appContext
        if (events == null && AppConfig.autoSyncEnabled && ctx != null) start(ctx)
        events?.trySend(Unit)
    }
    fun refreshInterval() = triggerCatchUp()

    private suspend fun config(ctx: Context): JSONObject? {
        val base = AppConfig.getBaseUrl()
        val (pairedUser, token) = Request.syncSession() ?: return null
        if (AppConfig.getBaseUrl() != base || RootKeepAlive.paused.value) return null
        val mappings = if (AppConfig.forceKeepAliveEnabled) JSONArray() else
            com.sunyuanling.filesync.core.BackendState.call("settings").getJSONArray("mappings")
        return JSONObject().put("base", base).put("server_id", AppConfig.getConfiguredBaseUrl())
            .put("paired_user", pairedUser).put("token", token).put("device", Request.deviceId()).put("use_saved_nodes", true)
            .put("ws_info", WebSocketManager.info(ctx)).put("ws_retry", AppConfig.wsReconnectIntervalMs)
            .put("mappings", mappings).put("interval", AppConfig.autoSyncIntervalMs)
    }

    internal fun invoke(client: ContentProviderClient, request: JSONObject): JSONObject {
        val reply = client.call("sync", request.toString(), null)
        val data = JSONObject(requireNotNull(reply?.getString("response")))
        check(!data.has("error")) { data.optString("error") }
        return data
    }

    private fun update(state: JSONObject) {
        pid.value = state.optInt("daemon_pid")
        activity.value = state.optString("message").ifBlank { state.optJSONObject("notice")?.optString("details") ?: "正在启动同步" }
        currentFolder.value = state.optJSONObject("folder")?.let {
            Request.json.decodeFromString<SyncFolderInfo>(it.toString())
        }
        val paths = state.optJSONArray("published") ?: return
        for (i in 0 until paths.length()) {
            val row = paths.getJSONArray(i)
            TransferPathStore.record(row.getString(0), row.getString(1), row.getString(2))
        }
    }

/** 建立界面与后台的订阅并处理补扫请求。退出订阅不代表用户要求停止持久任务。 */
    private suspend fun session(ctx: Context, queue: Channel<Unit>) {
        val client = requireNotNull(ctx.contentResolver.acquireUnstableContentProviderClient(DevicePairing.uri(ctx)))
        var last: String? = null
        var scan = false
        var persistent = false
        try {
            while (currentCoroutineContext().isActive && AppConfig.autoSyncEnabled) {
                persistent = AppConfig.forceKeepAliveEnabled
                if (persistent && !RootKeepAlive.refresh()) { activity.value = "后台已暂停"; return }
                if (!persistent && !networkAllowed()) { activity.value = "等待允许同步的网络"; return }
                val base = AppConfig.getBaseUrl()
                val stamp = listOf(base, AppConfig.getConfiguredBaseUrl(), AppConfig.autoSyncIntervalMs,
                    AppConfig.syncOnWifiOnly, persistent, AppConfig.wsReconnectIntervalMs).joinToString()
                val state = if (persistent && last == stamp) {
                    invoke(client, JSONObject().put("op","monitor").put("scan",scan))
                } else {
                    val cfg = config(ctx) ?: run { activity.value = "等待恢复认证"; return }
                    val request = JSONObject().put("config",cfg)
                        .put("op", if (persistent) "install" else if (scan) "scan" else "poll")
                        .put("scan",scan).put("wifi_only",AppConfig.syncOnWifiOnly)
                    invoke(client,request)
                }
                last = if (state.optBoolean("ready",true)) stamp else null
                update(state)
                scan = withTimeoutOrNull(3000) { queue.receive() } != null
            }
        } finally {
            pid.value = 0
            // 结束界面订阅时保留独立运行的后台同步任务。
            if (!persistent && !RootKeepAlive.paused.value) runCatching { invoke(client, JSONObject().put("op", "stop")) }
            client.close()
        }
    }

    internal fun networkAllowed(): Boolean {
        if (!AppConfig.syncOnWifiOnly) return true
        val cm = appContext?.getSystemService(ConnectivityManager::class.java) ?: return false
        val caps = cm.getNetworkCapabilities(cm.activeNetwork) ?: return false
        return caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) ||
            caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)
    }
}
