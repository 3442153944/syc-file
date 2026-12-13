package com.sunyuanling.filesync.ui.viewModel.data

import android.content.Context
import android.content.Intent
import android.util.Log
import androidx.core.content.ContextCompat
import com.example.filesync.data.sync.WebSocketManager
import com.example.filesync.data.sync.WsMessage
import com.sunyuanling.filesync.AppConfig
import com.sunyuanling.filesync.api.file.DownloadParams
import com.sunyuanling.filesync.api.file.FileApi
import com.sunyuanling.filesync.core.CoreDownloader
import com.sunyuanling.filesync.dataClass.DownloadItem
import com.sunyuanling.filesync.dataClass.DownloadStatus
import com.sunyuanling.filesync.service.DownloadService
import com.sunyuanling.filesync.ui.components.notice.DownloadNotificationHelper
import com.sunyuanling.filesync.util.TransferPathStore
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.ensureActive
import java.io.File
import java.util.concurrent.ConcurrentHashMap

/**
 * 下载控制单例（进程级唯一状态源）：只负责队列、进度、暂停/取消、通知与持久化。
 *
 * 真正的下载由 [CoreDownloader] 完成：
 *  - 平台侧只做 HTTP Range 取分片（系统网络栈）；
 *  - 节点选择走 net_core（NodeSelector，经 NodeFailover 生成 URL）；
 *  - 占位、分片聚合写入、blake3 校验、原子落盘全部在 sys_core（唯一实现）。
 */
object DownloadController {

    private const val TAG = "DownloadController"

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val json = Json { ignoreUnknownKeys = true }

    @Volatile
    private var appContext: Context? = null
    private var wsObserved = false
    private var restored = false

    private val _downloads = MutableStateFlow<List<DownloadItem>>(emptyList())
    val downloads: StateFlow<List<DownloadItem>> = _downloads.asStateFlow()

    private val jobs = ConcurrentHashMap<String, Job>()

    private val notificationIds = ConcurrentHashMap<String, Int>()
    private var nextNotificationId = 1000

    fun attach(context: Context) {
        if (appContext == null) {
            appContext = context.applicationContext
            DownloadNotificationHelper.createChannels(appContext!!)
        }
        if (!wsObserved) {
            wsObserved = true
            observeWebSocket()
        }
        if (!restored && AppConfig.persistentDownloadEnabled) {
            restored = true
            restorePendingDownloads()
        }
    }

    private fun restorePendingDownloads() {
        val pending = DownloadStore.load()
        if (pending.isEmpty()) return
        Log.d(TAG, "恢复 ${pending.size} 个未完成下载")
        _downloads.value = pending.map { it.copy(status = DownloadStatus.Waiting, verifying = false, speed = 0L) }
        ensureServiceRunning()
        pending.forEach { startDownload(it) }
    }

    private fun getNotificationId(downloadId: String): Int =
        notificationIds.getOrPut(downloadId) { nextNotificationId++ }

    private fun observeWebSocket() {
        scope.launch {
            WebSocketManager.messageFlow.filterNotNull().collect { msg ->
                when (msg) {
                    is WsMessage.Text -> handleWs(msg.content)
                    is WsMessage.Binary -> { /* 暂不处理 */ }
                }
            }
        }
    }

    private fun handleWs(content: String) {
        try {
            val obj = json.parseToJsonElement(content).jsonObject
            val type = obj["type"]?.jsonPrimitive?.content ?: return
            if (type == "file_download") {
                val data = obj["data"]?.jsonObject ?: return
                when (data["event"]?.jsonPrimitive?.content) {
                    "start" -> Log.d(TAG, "服务端通知开始下载: ${data["file_name"]?.jsonPrimitive?.content}")
                    "completed" -> Log.d(TAG, "服务端通知下载完成: ${data["file_name"]?.jsonPrimitive?.content}")
                }
            }
        } catch (e: Exception) {
            Log.e(TAG, "处理 WebSocket 消息失败", e)
        }
    }

    fun addDownload(
        path: String,
        name: String,
        saveDir: File,
        deviceId: String? = null,
        size: Long = 0L
    ) {
        val tempId = java.util.UUID.randomUUID().toString()
        val item = DownloadItem(
            downloadId = tempId,
            fileName = name,
            filePath = path,
            savePath = File(saveDir, name).absolutePath,
            totalSize = if (size > 0) size else 0L,
            downloadedSize = 0L,
            progress = 0,
            speed = 0L,
            status = DownloadStatus.Waiting,
            mimeType = "application/octet-stream",
            deviceId = deviceId,
            historyId = null,
            createTime = System.currentTimeMillis(),
            updateTime = System.currentTimeMillis()
        )
        _downloads.value = _downloads.value + item
        TransferPathStore.record(path, name, item.savePath)
        persistIfEnabled()
        File(item.savePath).parentFile?.mkdirs()
        ensureServiceRunning()
        startDownload(item)
    }

    private fun startDownload(item: DownloadItem) {
        jobs.remove(item.downloadId)?.cancel()

        val job = scope.launch(Dispatchers.IO, start = CoroutineStart.LAZY) {
            try {
                val url = FileApi.buildDownloadUrl(
                    DownloadParams(path = item.filePath, name = item.fileName, deviceId = item.deviceId ?: "")
                )

                CoreDownloader.download(
                    url = url,
                    targetPath = item.savePath,
                    totalSizeHint = item.totalSize,
                    onHistory = { id -> ensureActive(); update(item.downloadId) { it.copy(historyId = id) } },
                    onVerifying = {
                        ensureActive()
                        update(item.downloadId) {
                            it.copy(verifying = true, speed = 0, progress = 100, downloadedSize = it.totalSize)
                        }
                    },
                    onProgress = { done, total, speed ->
                        ensureActive()
                        update(item.downloadId) {
                            it.copy(
                                status = DownloadStatus.Downloading,
                                verifying = false,
                                totalSize = if (total > 0) total else it.totalSize,
                                downloadedSize = done,
                                progress = if (total > 0) ((done * 100) / total).toInt() else 0,
                                speed = speed,
                                updateTime = now()
                            )
                        }
                    },
                )

                withContext(Dispatchers.Main) { finishDownload(item) }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                ensureActive()
                Log.e(TAG, "下载失败: ${item.fileName}", e)
                val msg = e.message ?: "下载失败"
                update(item.downloadId) {
                    it.copy(
                        status = DownloadStatus.Failed,
                        verifying = false,
                        errorMessage = msg,
                        speed = 0L,
                        updateTime = now()
                    )
                }
                appContext?.let { ctx ->
                    DownloadNotificationHelper.showFailed(
                        ctx,
                        getNotificationId(item.downloadId),
                        item.fileName,
                        msg
                    )
                }
            }
        }
        jobs[item.downloadId] = job
        job.invokeOnCompletion { jobs.remove(item.downloadId, job) }
        job.start()
    }

    fun pauseDownload(downloadId: String) {
        val item = current(downloadId) ?: return
        if (item.verifying || (item.status != DownloadStatus.Downloading && item.status != DownloadStatus.Waiting)) return
        jobs[downloadId]?.cancel()
        update(downloadId) {
            it.copy(status = DownloadStatus.Paused, verifying = false, speed = 0L, updateTime = now())
        }
        Log.d(TAG, "暂停下载: $downloadId")
    }

    fun resumeDownload(downloadId: String) {
        val item = current(downloadId) ?: return
        if (item.status != DownloadStatus.Paused && item.status != DownloadStatus.Waiting) {
            Log.w(TAG, "只能恢复暂停/等待的下载")
            return
        }
        ensureServiceRunning()
        update(downloadId) {
            it.copy(status = DownloadStatus.Waiting, speed = 0L, updateTime = now())
        }
        startDownload(item)
        Log.d(TAG, "恢复下载: $downloadId")
    }

    fun cancelDownload(downloadId: String) {
        jobs.remove(downloadId)?.cancel()
        notificationIds.remove(downloadId)?.let { id ->
            appContext?.let { ctx -> DownloadNotificationHelper.cancel(ctx, id) }
        }
        remove(downloadId)
        Log.d(TAG, "取消下载: $downloadId")
    }

    fun removeDownload(downloadId: String) {
        notificationIds.remove(downloadId)?.let { id ->
            appContext?.let { ctx -> DownloadNotificationHelper.cancel(ctx, id) }
        }
        remove(downloadId)
    }

    fun retryDownload(downloadId: String) {
        val item = current(downloadId) ?: return
        if (item.status != DownloadStatus.Failed) {
            Log.w(TAG, "只能重试失败的下载")
            return
        }
        notificationIds.remove(downloadId)?.let { id ->
            appContext?.let { ctx -> DownloadNotificationHelper.cancel(ctx, id) }
        }
        update(downloadId) {
            it.copy(
                status = DownloadStatus.Waiting,
                downloadedSize = 0L,
                progress = 0,
                speed = 0L,
                errorMessage = null,
                updateTime = now()
            )
        }
        ensureServiceRunning()
        startDownload(current(downloadId) ?: return)
    }

    fun isServiceNeeded(): Boolean = _downloads.value.any {
        it.status == DownloadStatus.Downloading ||
                it.status == DownloadStatus.Paused ||
                it.status == DownloadStatus.Waiting
    }

    private fun ensureServiceRunning() {
        val ctx = appContext ?: return
        ContextCompat.startForegroundService(ctx, Intent(ctx, DownloadService::class.java))
    }

    @Synchronized
    private fun update(id: String, fn: (DownloadItem) -> DownloadItem) {
        val cur = _downloads.value
        val idx = cur.indexOfFirst { it.downloadId == id }
        if (idx >= 0) {
            val list = cur.toMutableList()
            list[idx] = fn(list[idx])
            _downloads.value = list
            persistIfEnabled()
        }
    }

    private fun finishDownload(item: DownloadItem) {
        update(item.downloadId) {
            it.copy(
                status = DownloadStatus.Completed,
                verifying = false,
                progress = 100,
                downloadedSize = if (it.totalSize > 0) it.totalSize else it.downloadedSize,
                speed = 0L,
                updateTime = now()
            )
        }
        val ctx = appContext ?: return
        DownloadNotificationHelper.showComplete(
            ctx,
            getNotificationId(item.downloadId),
            item.fileName,
            current(item.downloadId)?.totalSize ?: 0L,
            item.savePath
        )
    }

    private fun current(id: String) = _downloads.value.firstOrNull { it.downloadId == id }

    private fun remove(id: String) {
        _downloads.value = _downloads.value.filterNot { it.downloadId == id }
        persistIfEnabled()
    }

    private fun persistIfEnabled() {
        if (!AppConfig.persistentDownloadEnabled) return
        val pending = _downloads.value.filter {
            it.status == DownloadStatus.Downloading ||
                    it.status == DownloadStatus.Paused ||
                    it.status == DownloadStatus.Waiting
        }
        if (pending.isEmpty()) DownloadStore.clear() else DownloadStore.save(pending)
    }

    private fun now() = System.currentTimeMillis()
}
