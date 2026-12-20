package com.sunyuanling.filesync.ui.components.serverSetting

import com.sunyuanling.filesync.core.BackendState
import org.json.JSONObject
import android.util.Log
import com.sunyuanling.filesync.AppConfig
import com.sunyuanling.filesync.LogLevel
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json

/** 后台保存的偏好。未保存过的字段使用当前应用默认值，不覆盖用户已有设置。 */
@Serializable
private data class Preferences(
    /** 服务器域名或地址，不含端口。 */
    val server: String? = null,
    /** 服务端部署的路径前缀。 */
    val routePath: String? = null,
    /** 是否通过 HTTPS 连接服务器。 */
    val isHttps: Boolean? = null,
    /** 服务器监听端口。 */
    val port: Int? = null,
    /** HTTP 建立连接的超时时间，单位为毫秒。 */
    val connectTimeoutMs: Int? = null,
    /** HTTP 等待响应数据的超时时间，单位为毫秒。 */
    val readTimeoutMs: Int? = null,
    /** WebSocket 断开后的重试间隔，单位为毫秒。 */
    val wsReconnectIntervalMs: Long? = null,
    /** 上传分片大小，单位为字节。 */
    val uploadChunkSize: Int? = null,
    /** 允许同时上传的文件数。 */
    val maxConcurrentUploads: Int? = null,
    /** 允许同时下载的文件数。 */
    val maxConcurrentDownloads: Int? = null,
    /** 用户下载文件的默认目录。 */
    val downloadDir: String? = null,
    /** 是否启用自动同步。 */
    val autoSyncEnabled: Boolean? = null,
    /** 后台扫描间隔，单位为毫秒，与系统调度间隔分开。 */
    val autoSyncIntervalMs: Long? = null,
    /** 是否仅在无线局域网或以太网下同步。 */
    val syncOnWifiOnly: Boolean? = null,
    /** 是否允许持久化下载任务。 */
    val persistentDownloadEnabled: Boolean? = null,
    /** 是否启用常驻服务，关闭后主界面不会自动解除暂停。 */
    val forceKeepAliveEnabled: Boolean? = null,
    /** 本地日志记录级别。 */
    val loggerLevel: LogLevel? = null,
    /** 本地日志目录。 */
    val logDir: String? = null,
    /** 单个日志文件的最大字节数。 */
    val logMaxFileSizeBytes: Long? = null,
    /** 最多保留的日志文件数量。 */
    val logMaxFileCount: Int? = null,
    /** Root 模式下是否从用户目录开始浏览。 */
    val isUserRoot: Boolean? = null,
    /** 文件列表每页的条目数量。 */
    val filePageSize: Int? = null,
) {
    /** 应用服务端返回的偏好，缺失项保持当前值。 */
    fun applyToApp() {
        server?.let { AppConfig.server = it }
        routePath?.let { AppConfig.routePath = it }
        isHttps?.let { AppConfig.isHttps = it }
        port?.let { AppConfig.port = it }
        connectTimeoutMs?.let { AppConfig.connectTimeoutMs = it }
        readTimeoutMs?.let { AppConfig.readTimeoutMs = it }
        wsReconnectIntervalMs?.let { AppConfig.wsReconnectIntervalMs = it }
        uploadChunkSize?.let { AppConfig.uploadChunkSize = it }
        maxConcurrentUploads?.let { AppConfig.maxConcurrentUploads = it }
        maxConcurrentDownloads?.let { AppConfig.maxConcurrentDownloads = it }
        downloadDir?.let { AppConfig.downloadDir = it }
        autoSyncEnabled?.let { AppConfig.autoSyncEnabled = it }
        autoSyncIntervalMs?.let { AppConfig.autoSyncIntervalMs = it }
        syncOnWifiOnly?.let { AppConfig.syncOnWifiOnly = it }
        persistentDownloadEnabled?.let { AppConfig.persistentDownloadEnabled = it }
        forceKeepAliveEnabled?.let { AppConfig.forceKeepAliveEnabled = it }
        loggerLevel?.let { AppConfig.loggerLevel = it }
        logDir?.let { AppConfig.logDir = it }
        logMaxFileSizeBytes?.let { AppConfig.logMaxFileSizeBytes = it }
        logMaxFileCount?.let { AppConfig.logMaxFileCount = it }
        isUserRoot?.let { AppConfig.isUserRoot = it }
        filePageSize?.let { AppConfig.filePageSize = it }
    }
}

/** 在界面配置和后台偏好之间转换，JSON 只用于跨进程传输。 */
object ConfigManager {
    private val json = Json { ignoreUnknownKeys = true }

    /** 一次性提交当前偏好及对应服务器，避免切换服务器时混用旧映射。 */
    @Synchronized
    fun save() {
        val prefs = Preferences(
            server = AppConfig.server,
            routePath = AppConfig.routePath.trimEnd('/'),
            isHttps = AppConfig.isHttps,
            port = AppConfig.port,
            connectTimeoutMs = AppConfig.connectTimeoutMs,
            readTimeoutMs = AppConfig.readTimeoutMs,
            wsReconnectIntervalMs = AppConfig.wsReconnectIntervalMs,
            uploadChunkSize = AppConfig.uploadChunkSize,
            maxConcurrentUploads = AppConfig.maxConcurrentUploads,
            maxConcurrentDownloads = AppConfig.maxConcurrentDownloads,
            downloadDir = AppConfig.downloadDir,
            autoSyncEnabled = AppConfig.autoSyncEnabled,
            autoSyncIntervalMs = AppConfig.autoSyncIntervalMs,
            syncOnWifiOnly = AppConfig.syncOnWifiOnly,
            persistentDownloadEnabled = AppConfig.persistentDownloadEnabled,
            forceKeepAliveEnabled = AppConfig.forceKeepAliveEnabled,
            loggerLevel = AppConfig.loggerLevel,
            logDir = AppConfig.logDir,
            logMaxFileSizeBytes = AppConfig.logMaxFileSizeBytes,
            logMaxFileCount = AppConfig.logMaxFileCount,
            isUserRoot = AppConfig.isUserRoot,
            filePageSize = AppConfig.filePageSize,
        )
        BackendState.call(
            "preferences",
            JSONObject()
                .put("prefs", JSONObject(json.encodeToString(prefs)))
                .put("server_id", AppConfig.getConfiguredBaseUrl())
        )
    }

    /** 首次接入独立服务时启用后台运行，写入失败时保留原有偏好。 */
    @Synchronized
    fun enableBackground() {
        if (AppConfig.forceKeepAliveEnabled) return
        AppConfig.forceKeepAliveEnabled = true
        try {
            save()
        } catch (e: Exception) {
            AppConfig.forceKeepAliveEnabled = false
            Log.w("ConfigManager", "未能保存后台运行设置", e)
        }
    }

    /** 先完整解码再应用，避免格式错误导致部分设置被覆盖。 */
    @Synchronized
    fun load() {
        val data = BackendState.call("settings").getJSONObject("prefs")
        json.decodeFromString<Preferences>(data.toString()).applyToApp()
    }

    fun init() {
        runCatching { load() }.onFailure { Log.e("ConfigManager", "后台配置读取失败", it) }
    }
}
