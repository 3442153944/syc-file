package com.sunyuanling.filesync.ui.components.serverSetting

import android.os.Environment
import android.util.Log
import com.sunyuanling.filesync.AppConfig
import com.sunyuanling.filesync.LogLevel
import java.io.File
import java.util.Properties

object ConfigManager {
    private var directoryName = "FileSync"
    fun useIsolatedTestStorage() { directoryName = "FileSync-mesh-test" }

    private val configFile: File
        get() {
            val dir = File(Environment.getExternalStorageDirectory(), directoryName)
            if (!dir.exists()) dir.mkdirs()
            return File(dir, "config.conf")
        }

    @Synchronized
    fun save() {
        val props = Properties()
        props["server"] = AppConfig.server
        props["port"] = AppConfig.port.toString()
        props["isHttps"] = AppConfig.isHttps.toString()
        props["connectTimeoutMs"] = AppConfig.connectTimeoutMs.toString()
        props["readTimeoutMs"] = AppConfig.readTimeoutMs.toString()
        props["wsReconnectIntervalMs"] = AppConfig.wsReconnectIntervalMs.toString()
        props["uploadChunkSize"] = AppConfig.uploadChunkSize.toString()
        props["maxConcurrentUploads"] = AppConfig.maxConcurrentUploads.toString()
        props["maxConcurrentDownloads"] = AppConfig.maxConcurrentDownloads.toString()
        props["downloadDir"] = AppConfig.downloadDir
        props["autoSyncEnabled"] = AppConfig.autoSyncEnabled.toString()
        props["autoSyncIntervalMs"] = AppConfig.autoSyncIntervalMs.toString()
        props["syncOnWifiOnly"] = AppConfig.syncOnWifiOnly.toString()
        props["persistentDownloadEnabled"] = AppConfig.persistentDownloadEnabled.toString()
        props["forceKeepAliveEnabled"] = AppConfig.forceKeepAliveEnabled.toString()
        props["loggerLevel"] = AppConfig.loggerLevel.name
        props["logDir"] = AppConfig.logDir
        props["logMaxFileSizeBytes"] = AppConfig.logMaxFileSizeBytes.toString()
        props["logMaxFileCount"] = AppConfig.logMaxFileCount.toString()
        props["isUserRoot"] = AppConfig.isUserRoot.toString()
        props["routePath"] = AppConfig.routePath.trimEnd('/')
        props["filePageSize"] = AppConfig.filePageSize.toString()
        val atomic = android.util.AtomicFile(configFile)
        val stream = atomic.startWrite()
        try {
            props.store(stream, "FileSync config")
            atomic.finishWrite(stream)
        } catch (e: Exception) {
            atomic.failWrite(stream)
            throw e
        }
    }

    @Synchronized
    fun load() {
        val atomic = android.util.AtomicFile(configFile)
        val props = Properties()
        try {
            atomic.openRead().use { props.load(it) }
        } catch (_: java.io.FileNotFoundException) { return }

        AppConfig.server = props["server"] as? String ?: AppConfig.server
        AppConfig.port = props["port"]?.toString()?.toIntOrNull() ?: AppConfig.port
        AppConfig.isHttps = props["isHttps"]?.toString()?.toBooleanStrictOrNull() ?: AppConfig.isHttps
        AppConfig.connectTimeoutMs = props["connectTimeoutMs"]?.toString()?.toIntOrNull() ?: AppConfig.connectTimeoutMs
        AppConfig.readTimeoutMs = props["readTimeoutMs"]?.toString()?.toIntOrNull() ?: AppConfig.readTimeoutMs
        AppConfig.wsReconnectIntervalMs = props["wsReconnectIntervalMs"]?.toString()?.toLongOrNull() ?: AppConfig.wsReconnectIntervalMs
        AppConfig.uploadChunkSize = props["uploadChunkSize"]?.toString()?.toIntOrNull() ?: AppConfig.uploadChunkSize
        AppConfig.maxConcurrentUploads = props["maxConcurrentUploads"]?.toString()?.toIntOrNull() ?: AppConfig.maxConcurrentUploads
        AppConfig.maxConcurrentDownloads = props["maxConcurrentDownloads"]?.toString()?.toIntOrNull() ?: AppConfig.maxConcurrentDownloads
        AppConfig.downloadDir = props["downloadDir"] as? String ?: AppConfig.downloadDir
        AppConfig.autoSyncEnabled = props["autoSyncEnabled"]?.toString()?.toBooleanStrictOrNull() ?: AppConfig.autoSyncEnabled
        AppConfig.autoSyncIntervalMs = props["autoSyncIntervalMs"]?.toString()?.toLongOrNull() ?: AppConfig.autoSyncIntervalMs
        AppConfig.syncOnWifiOnly = props["syncOnWifiOnly"]?.toString()?.toBooleanStrictOrNull() ?: AppConfig.syncOnWifiOnly
        AppConfig.persistentDownloadEnabled = props["persistentDownloadEnabled"]?.toString()?.toBooleanStrictOrNull() ?: AppConfig.persistentDownloadEnabled
        AppConfig.forceKeepAliveEnabled = props["forceKeepAliveEnabled"]?.toString()?.toBooleanStrictOrNull() ?: AppConfig.forceKeepAliveEnabled
        AppConfig.loggerLevel = props["loggerLevel"]?.toString()
            ?.let { runCatching { LogLevel.valueOf(it) }.getOrNull() } ?: AppConfig.loggerLevel
        AppConfig.logDir = props["logDir"] as? String ?: AppConfig.logDir
        AppConfig.logMaxFileSizeBytes = props["logMaxFileSizeBytes"]?.toString()?.toLongOrNull() ?: AppConfig.logMaxFileSizeBytes
        AppConfig.logMaxFileCount = props["logMaxFileCount"]?.toString()?.toIntOrNull() ?: AppConfig.logMaxFileCount
        AppConfig.isUserRoot = props["isUserRoot"]?.toString()?.toBooleanStrictOrNull() ?: AppConfig.isUserRoot
        AppConfig.filePageSize = props["filePageSize"]?.toString()?.toIntOrNull() ?: AppConfig.filePageSize
        AppConfig.routePath = (props["routePath"] as? String ?: AppConfig.routePath.trimEnd('/'))
    }

    fun init() {
        try {
            if (!configFile.exists()) {
                save()
            } else {
                load()
            }
        }
        catch (e: Exception) {
            // 没有权限就跳过，等权限申请完再初始化
            Log.w("ConfigManager", "配置文件读取失败，等待权限: ${e.message}")
        }
    }
}
