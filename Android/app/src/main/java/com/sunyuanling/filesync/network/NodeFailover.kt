package com.sunyuanling.filesync.network

import android.content.Context
import com.sunyuanling.filesync.core.BackendState
import org.json.JSONObject
import com.sunyuanling.filesync.AppConfig
import com.sunyuanling.filesync.share.normalizeShareBase
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.json.*
import okhttp3.OkHttpClient
import okhttp3.Request
import java.util.concurrent.TimeUnit

/** 灾备仅改变新请求入口；探测不携带登录令牌，只有同后端入口才允许接管。 */
object NodeFailover {
    data class State(val active: String = "", val message: String = "等待检查", val checking: Boolean = false,
        val nodes: List<com.sunyuanling.filesync.core.NodeSelector.Health> = emptyList())
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val probeClient = OkHttpClient.Builder().connectTimeout(3, TimeUnit.SECONDS)
        .readTimeout(3, TimeUnit.SECONDS).callTimeout(4, TimeUnit.SECONDS)
        .followRedirects(false).build()
    private val state = MutableStateFlow(State())
    val status = state.asStateFlow()
    @Volatile private var preferences: Map<String,String>? = null
    @Synchronized
    private fun remember(key: String, value: String) {
        if (preferences?.get(key) == value) return
        BackendState.call("network_set",JSONObject().put("name",key).put("value",value))
        preferences = preferences.orEmpty() + (key to value)
    }
    @Volatile private var selected: Pair<String, String>? = null
    private val selectionMutex = Mutex()
    private var appContext: Context? = null
    private var job: Job? = null
    private var lastFailureCheck = 0L
    /** 每个入口连续探测失败次数：单次 ping 超时不换路，避免弱网下入口来回甩。 */
    private val failureStreaks = mutableMapOf<String, Int>()
    /** 上一次自动切换的毫秒时间戳，用于切换冷却。 */
    @Volatile private var lastAutoSwitchMs = 0L
    /** 连续失败多少次才判定当前入口故障。 */
    private val minFailures = 2
    /** 两次自动切换的最小间隔。 */
    private val switchCooldownMs = 60_000L
    fun reportFailure(url: String) {
        if (!url.startsWith(effective(AppConfig.getConfiguredBaseUrl()) + "/")) return
        synchronized(this) {
            val now = android.os.SystemClock.elapsedRealtime()
            if (now - lastFailureCheck < 5_000) return
            lastFailureCheck = now
        }
        scope.launch { checkNow() }
    }
    var enabled: Boolean
        get() = preferences?.get("enabled")?.toBooleanStrictOrNull() ?: true
        set(value) { remember("enabled",value.toString()); scope.launch { checkNow() } }
    var backups: String
        get() = preferences?.get("backups") ?: ""
        set(value) {
            val normalized = value.lineSequence().filter { it.isNotBlank() }.map(::normalizeShareBase).distinct().toList()
            require(normalized.size <= 8) { "最多设置 8 个备用入口" }
            remember("backups",normalized.joinToString("\n"))
        }

    fun init(context: Context) {
        if (preferences != null) return
        val state = BackendState.call("network")
        preferences = state.keys().asSequence().associateWith { state.getString(it) }
        appContext = context.applicationContext
        val configured = AppConfig.getConfiguredBaseUrl()
        preferences?.get("selected:$configured")?.let { selected = configured to it }
        val connectivity = context.getSystemService(Context.CONNECTIVITY_SERVICE) as android.net.ConnectivityManager
        connectivity.registerDefaultNetworkCallback(object : android.net.ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: android.net.Network) { scope.launch { checkNow() } }
            override fun onLost(network: android.net.Network) { scope.launch { checkNow() } }
        })
        job = scope.launch { while (isActive) { checkNow(); delay(30_000) } }
    }

    fun effective(configured: String): String = selected?.takeIf { it.first == configured }?.second ?: configured

    /** 手动选择也必须通过实时探测与同后端校验；关闭自动灾备不影响手动选择。 */
    suspend fun selectNow(url: String) = refresh(normalizeShareBase(url))

    private fun activate(configured: String, url: String) {
        val previous = effective(configured)
        selected = configured to url
        remember("selected:$configured",url)
        if (previous != url) appContext?.let {
            com.example.filesync.data.sync.WebSocketManager.onEndpointChanged(it)
        }
    }

    suspend fun checkNow() = refresh(null)

    private suspend fun refresh(requested: String?) = withContext(Dispatchers.IO) { selectionMutex.withLock {
        try {
            val configured = AppConfig.getConfiguredBaseUrl()
            val active = effective(configured)
            state.value = state.value.copy(active = active, message = "检查入口中", checking = true)
            val entries = (listOf(configured) + backups.lineSequence().filter { it.isNotBlank() }.toList()).distinct()
            require(requested == null || requested in entries) { "请先保存该备用入口" }
            val reports = coroutineScope { entries.map { url -> async {
                val started = android.os.SystemClock.elapsedRealtime()
                val backend = probe(url)
                com.sunyuanling.filesync.core.NodeSelector.Health(url, backend != null,
                    android.os.SystemClock.elapsedRealtime() - started, backend.orEmpty())
            } }.awaitAll() }
            // 连续失败计数：只有连续不可达才算故障。弱网/基站切换时单次 ping 超时很常见，
            // 一次失败就换入口会让在途请求和 WS 反复重建，速度反而更差。
            val streaks = synchronized(failureStreaks) {
                reports.forEach { r ->
                    if (r.reachable) failureStreaks.remove(r.id)
                    else failureStreaks[r.id] = (failureStreaks[r.id] ?: 0) + 1
                }
                reports.map { r -> r.copy(failures = failureStreaks[r.id] ?: 0) }
            }
            val activeHealthy = streaks.firstOrNull { it.id == active }?.reachable == true
            val key = "backend:$configured"
            reports.firstOrNull { it.id == configured && it.reachable }?.let {
                remember(key,it.backend)
            }
            val expected = preferences?.get(key).orEmpty()
            // Kotlin 只提交探测结果；健康入口保留、同后端校验和延迟排序全部交给 Rust。
            val now = System.currentTimeMillis()
            if (requested != null) {
                // 手动选择以用户意图为准：跳过失败计数与冷却，但仍要可达且同后端。
                val manual = com.sunyuanling.filesync.core.NodeSelector.select(
                    com.sunyuanling.filesync.core.NodeSelector.Input(
                        requested, false, expected, streaks, 1, 0, 0, now))
                if (configured != AppConfig.getConfiguredBaseUrl()) return@withContext
                if (manual != requested) {
                    state.value = State(active, "所选入口不可达或不属于同一后端", false, reports)
                } else {
                    activate(configured, requested)
                    state.value = State(requested, "已手动切换入口", false, reports)
                }
                return@withContext
            }
            val decision = com.sunyuanling.filesync.core.NodeSelector.select(
                com.sunyuanling.filesync.core.NodeSelector.Input(
                    active, enabled, expected, streaks, minFailures, switchCooldownMs, lastAutoSwitchMs, now))
            if (configured != AppConfig.getConfiguredBaseUrl()) return@withContext
            when {
                !enabled ->
                    state.value = State(active, if (activeHealthy) "自动灾备已关闭" else "自动灾备已关闭，当前入口不可达", false, reports)
                decision == null ->
                    state.value = State(active, "没有可用的同后端入口，等待网络恢复", false, reports)
                decision == active ->
                    // 可达但只是慢：保持当前入口；不可达但还没到阈值/冷却中：继续观察。
                    state.value = State(active,
                        if (activeHealthy) "主入口正常" else "入口抖动或冷却中，保持当前入口", false, reports)
                else -> {
                    activate(configured, decision)
                    lastAutoSwitchMs = now
                    synchronized(failureStreaks) { failureStreaks.clear() }
                    state.value = State(decision, "备用入口接管中", false, reports)
                }
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            state.value = state.value.copy(active = effective(AppConfig.getConfiguredBaseUrl()), message = e.message ?: "节点检查失败", checking = false)
        } finally { state.value = state.value.copy(checking = false) }
    } }

    private fun probe(base: String): String? = runCatching {
        probeClient.newCall(Request.Builder().url("$base/v1/ping").build()).execute().use {
            if (!it.isSuccessful) return@use null
            val obj = com.sunyuanling.filesync.network.Request.json.parseToJsonElement(it.body?.string().orEmpty()).jsonObject
            if (obj["code"]?.jsonPrimitive?.intOrNull != 200) return@use null
            val data = obj["data"]?.jsonObject ?: return@use null
            if (data["status"]?.jsonPrimitive?.content != "ok") return@use null
            data["node"]?.jsonPrimitive?.content?.takeIf(String::isNotBlank)
        }
    }.getOrNull()
}

