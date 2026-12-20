package com.sunyuanling.filesync.ui.viewModel.data

import android.content.Context
import android.os.SystemClock
import android.widget.Toast
import com.sunyuanling.filesync.core.TransferBackend
import com.sunyuanling.filesync.dataClass.DownloadItem
import com.sunyuanling.filesync.dataClass.DownloadStatus
import com.sunyuanling.filesync.util.TransferPathStore
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.*
import org.json.JSONObject
import java.io.File
import java.util.UUID

/** 只负责命令提交和视图映射。Rust 任务中心独占文件、队列和断点。 */
object DownloadController {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val rows = MutableStateFlow<List<DownloadItem>>(emptyList())
    val downloads: StateFlow<List<DownloadItem>> = rows.asStateFlow()
    private var context: Context? = null
    private data class Sample(val time: Long, val bytes: Long)

    @Synchronized
    fun attach(context: Context) {
        if (this.context != null) return
        this.context = context.applicationContext
        scope.launch {
            val samples = mutableMapOf<String, Sample>()
            TransferBackend.tasks.collect { tasks ->
                val now = SystemClock.elapsedRealtime()
                val previous = rows.value.associateBy { it.downloadId }
                rows.value = tasks.filter { it.optString("kind") == "download" && it.optString("state") != "cancelled" }
                    .map { row ->
                        val id = row.getString("id")
                        val status = when (row.optString("state")) {
                            "running" -> DownloadStatus.Downloading
                            "paused" -> DownloadStatus.Paused
                            "completed" -> DownloadStatus.Completed
                            "failed" -> DownloadStatus.Failed
                            else -> DownloadStatus.Waiting
                        }
                        val total = row.optLong("total").coerceAtLeast(0)
                        val done = row.optLong("done").coerceAtLeast(0)
                        val sample = samples[id]
                        val speed = when {
                            status != DownloadStatus.Downloading || sample == null || done < sample.bytes -> 0L
                            now - sample.time < 250 -> previous[id]?.speed ?: 0L
                            else -> (done - sample.bytes) * 1000L / (now - sample.time)
                        }
                        if (sample == null || now - sample.time >= 250 || status != DownloadStatus.Downloading)
                            samples[id] = Sample(now, done)
                        val extra = row.optJSONObject("extra")
                        DownloadItem(
                            downloadId = id, fileName = row.optString("name"), filePath = row.optString("remote"),
                            savePath = row.optString("path"), totalSize = total, downloadedSize = done,
                            progress = when {
                                status == DownloadStatus.Completed -> 100
                                total <= 0 -> 0
                                else -> (100.0 * done / total).toInt().coerceIn(0, 100)
                            },
                            status = status, speed = speed, mimeType = "application/octet-stream",
                            verifying = status == DownloadStatus.Downloading && total > 0 && done >= total,
                            deviceId = extra?.optString("source_device_id")?.takeIf { it.isNotBlank() },
                            historyId = row.optJSONObject("result")?.optInt("history_id")?.takeIf { it > 0 },
                            createTime = extra?.optLong("created_ms")?.takeIf { it > 0 } ?: System.currentTimeMillis(),
                            errorMessage = row.optString("error").takeIf { it.isNotBlank() }
                        )
                    }
                samples.keys.retainAll(rows.value.mapTo(hashSetOf()) { it.downloadId })
            }
        }
    }

    private fun submit(action: () -> Unit) {
        scope.launch {
            try { action() }
            catch (e: CancellationException) { throw e }
            catch (e: Exception) {
                withContext(Dispatchers.Main) {
                    context?.let { Toast.makeText(it, e.message ?: "下载请求失败", Toast.LENGTH_LONG).show() }
                }
            }
        }
    }

    fun addDownload(path: String, name: String, saveDir: File, deviceId: String? = null, size: Long = 0L) = submit {
        require(name.isNotBlank() && name !in setOf(".", "..") && name.none { it == '/' || it == '\\' || it == '\u0000' }) { "文件名无效" }
        val target = File(saveDir, name).absolutePath
        val request = JSONObject().put("id", UUID.randomUUID().toString()).put("kind", "download")
            .put("remote", path).put("path", target).put("name", name).put("total", size.coerceAtLeast(0))
            .put("extra", JSONObject().put("source_device_id", deviceId.orEmpty()).put("created_ms", System.currentTimeMillis()))
        TransferBackend.call("transfer_add", request)
        TransferPathStore.record(path, name, target)
    }

    private fun command(op: String, id: String) = submit { TransferBackend.call(op, JSONObject().put("id", id)) }
    fun pauseDownload(downloadId: String) = command("transfer_pause", downloadId)
    fun resumeDownload(downloadId: String) = command("transfer_resume", downloadId)
    fun cancelDownload(downloadId: String) = command("transfer_cancel", downloadId)
    fun removeDownload(downloadId: String) = command("transfer_remove", downloadId)
    fun retryDownload(downloadId: String) = command("transfer_retry", downloadId)
}
