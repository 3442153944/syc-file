package com.example.filesync.data.sync

import android.content.Context
import android.util.Base64
import android.util.Log
import com.sunyuanling.filesync.AppConfig
import com.sunyuanling.filesync.core.DevicePairing
import com.sunyuanling.filesync.network.AuthManager
import com.sunyuanling.filesync.network.NodeFailover
import com.sunyuanling.filesync.network.Request
import com.sunyuanling.filesync.util.DeviceInfoUtil
import java.io.ByteArrayOutputStream
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.*
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.json.Json
import org.json.JSONObject

/** 界面只订阅事件，连接、重连和 file_sync 消息投递由 Rust 负责。 */
object WebSocketManager {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val owner = Mutex()
    private var job: Job? = null
    private val _connectionState = MutableStateFlow<WsState>(WsState.Disconnected)
    val connectionState = _connectionState.asStateFlow()
    private val _messageFlow = MutableStateFlow<WsMessage?>(null)
    val messageFlow = _messageFlow.asStateFlow()
    private val _events = MutableSharedFlow<WsMessage>(extraBufferCapacity = 256)
    val events = _events.asSharedFlow()

    private val details by lazy { java.util.concurrent.atomic.AtomicReference<String>() }
    internal fun info(ctx: Context): JSONObject {
        val text = details.get() ?: Json.encodeToString(DeviceInfoUtil.collect(ctx)).also { details.set(it) }
        return JSONObject(text).put("deviceId", Request.deviceId())
    }

    @Synchronized
    fun connect(context: Context) {
        if (job?.isActive == true) return
        val ctx = context.applicationContext
        _connectionState.value = WsState.Connecting
        job = scope.launch { owner.withLock { subscribe(ctx) } }
    }

    private suspend fun subscribe(ctx: Context) {
        var fragment: ByteArrayOutputStream? = null
        var previousLost = 0L
        var offline = false
        try {
            while (currentCoroutineContext().isActive) {
                try {
                    val base = AppConfig.getBaseUrl()
                    val session = Request.syncSession()
                    if (session == null) {
                        _connectionState.value = WsState.Error("等待登录")
                        if (!Request.awaitingPairedNetwork()) return
                        delay(3000)
                        continue
                    }
                    val (user, token) = session
                    if (base != AppConfig.getBaseUrl()) continue
                    val cfg = JSONObject().put("base", base).put("device", Request.deviceId())
                        .put("server_id", base).put("paired_user", user).put("token", token)
                        .put("interval", 60000).put("mappings", org.json.JSONArray())
                        .put("ws_info", info(ctx)).put("ws_retry", AppConfig.wsReconnectIntervalMs)
                    val response = ctx.contentResolver.call(DevicePairing.uri(ctx), "sync",
                        JSONObject().put("op", "ws_poll").put("config", cfg).toString(), null)
                    currentCoroutineContext().ensureActive()
                    if (base != AppConfig.getBaseUrl()) continue
                    val data = JSONObject(requireNotNull(response?.getString("response")))
                    val state = data.optString("state")
                    _connectionState.value = when (state) {
                        "connected" -> WsState.Connected
                        "offline" -> WsState.Error("服务器暂不可达")
                        "unauthorized" -> WsState.Error("登录已过期")
                        else -> WsState.Connecting
                    }
                    if (state == "unauthorized" && user.isEmpty() && Request.getToken() == token) {
                        Request.clearToken()
                        AuthManager.notifyTokenExpired()
                        return
                    }
                    if (state == "offline" && !offline) NodeFailover.checkNow()
                    if (state != "connecting") offline = state == "offline"
                    val lost = data.optLong("lost")
                    if (lost > previousLost) Log.w("WebSocketManager", "UI 消息缓冲已满，累计丢弃 $lost 条")
                    previousLost = lost
                    val frames = data.optJSONArray("frames")
                    for (i in 0 until (frames?.length() ?: 0)) {
                        val frame = frames!!.getJSONArray(i)
                        if (frame.getBoolean(2)) fragment = ByteArrayOutputStream()
                        val buffer = fragment ?: continue
                        buffer.write(Base64.decode(frame.getString(1), Base64.NO_WRAP))
                        if (frame.getBoolean(3)) {
                            fragment = null
                            val msg = if (frame.getBoolean(0)) WsMessage.Binary(buffer.toByteArray())
                                else WsMessage.Text(buffer.toString("UTF-8"))
                            _messageFlow.value = msg
                            _events.emit(msg)
                        }
                    }
                    if (!data.optBoolean("more")) delay(if (state == "connected") 500L else 1500L)
                } catch (e: CancellationException) {
                    throw e
                } catch (_: Exception) {
                    _connectionState.value = WsState.Error("等待核心服务")
                    delay(2000)
                }
            }
        } finally {
            runCatching { ctx.contentResolver.call(DevicePairing.uri(ctx), "sync", """{"op":"ws_detach"}""", null) }
        }
    }

    @Synchronized
    fun disconnect() {
        job?.cancel()
        job = null
        _messageFlow.value = null
        _connectionState.value = WsState.Disconnected
    }

    @Synchronized
    fun onEndpointChanged(context: Context) {
        if (job?.isActive != true) return
        disconnect()
        connect(context)
    }

    fun isConnected() = connectionState.value == WsState.Connected
    fun getConnectionState(): WsState = connectionState.value
    fun release() = disconnect()
}

sealed class WsMessage {
    data class Text(val content: String) : WsMessage()
    data class Binary(val data: ByteArray) : WsMessage() {
        override fun equals(other: Any?): Boolean {
            if (this === other) return true
            if (javaClass != other?.javaClass) return false
            other as Binary
            return data.contentEquals(other.data)
        }

        override fun hashCode(): Int {
            return data.contentHashCode()
        }
    }
}

/**
 * WebSocket 连接状态
 */
sealed class WsState {
    object Connecting : WsState()
    object Connected : WsState()
    object Disconnected : WsState()
    data class Error(val message: String) : WsState()
}
