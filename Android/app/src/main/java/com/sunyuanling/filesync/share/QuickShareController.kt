package com.sunyuanling.filesync.share

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import com.sunyuanling.filesync.AppConfig
import com.sunyuanling.filesync.api.user.UserApi
import com.sunyuanling.filesync.core.TransferBackend
import com.sunyuanling.filesync.ui.viewModel.user.UserStore
import com.sunyuanling.filesync.util.UploadStaging
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.collect
import java.io.File
import java.util.UUID

/** Android 管理临时 URI 权限、暂存和剪贴板。传输、进度和历史由 Rust 持有。 */
object QuickShareController {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private lateinit var context: Context
    private val staging = MutableStateFlow<List<ShareTask>>(emptyList())
    private val state = MutableStateFlow<List<ShareTask>>(emptyList())
    val tasks = state.asStateFlow()
    private val pendingCopy = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
    private val messages = MutableStateFlow("")
    val message = messages.asStateFlow()
    private val root get() = File(context.noBackupFilesDir, "client_core/quick-share")
    var autoCopy: Boolean
        get() = context.getSharedPreferences("quick_share", 0).getBoolean("auto_copy", true)
        set(value) { context.getSharedPreferences("quick_share", 0).edit().putBoolean("auto_copy", value).apply() }

    fun init(app: Context) {
        if (::context.isInitialized) return
        context = app.applicationContext
        scope.launch {
            combine(TransferBackend.tasks, staging) { rows, local ->
                val remote = rows.mapNotNull { row -> runCatching { ShareTransport.snapshot(row) }.getOrNull() }
                val known = remote.mapTo(hashSetOf()) { it.id }
                remote + local.filterNot { it.id in known }
            }.collect { all ->
                state.value = all
                all.forEach { task ->
                    val link = task.result
                    if (link != null && pendingCopy.remove(task.id) && isCurrent(task) && link.active) {
                        val copied = autoCopy && runCatching { copy(link.url(task.base)) }.isSuccess
                        messages.value = if (copied) "${task.name} 上传完成，链接已复制" else "${task.name} 上传完成，可在队列中复制链接"
                    }
                    if (task.state in setOf("已暂停", "失败", "已取消")) pendingCopy.remove(task.id)
                }
            }
        }
    }

    private fun isCurrent(task: ShareTask) = task.realm == AppConfig.getConfiguredBaseUrl() &&
        task.owner == UserStore.current?.id?.toLong()

    suspend fun account(): Long {
        UserStore.current?.let { return it.id.toLong() }
        val user = UserApi.verify().getOrThrow().data ?: error("请先登录")
        UserStore.setCurrent(user)
        return user.id.toLong()
    }

    suspend fun importUris(uris: List<Uri>) {
        require(uris.isNotEmpty() && uris.size <= 100) { "每次请选择 1–100 个文件" }
        val owner = account()
        val base = AppConfig.getBaseUrl()
        val realm = AppConfig.getConfiguredBaseUrl()
        for (uri in uris.distinct()) {
            currentCoroutineContext().ensureActive()
            require(uri.scheme == "content") { "仅接收系统授权的文件或媒体 URI" }
            val id = UUID.randomUUID().toString()
            val pending = ShareTask(id, "正在读取文件", "", 0, owner, base, realm, state = "正在暂存")
            staging.update { it + pending }
            try {
                val file = withContext(Dispatchers.IO) {
                    val resolver = context.contentResolver
                    val columns = arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
                    val info = resolver.query(uri, columns, null, null, null)?.use { cursor ->
                        if (!cursor.moveToFirst()) null else {
                            val name = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                            val size = cursor.getColumnIndex(OpenableColumns.SIZE)
                            (if (name >= 0) cursor.getString(name) else null) to
                                (if (size >= 0 && !cursor.isNull(size)) cursor.getLong(size) else 0L)
                        }
                    }
                    val name = info?.first?.takeIf { it.isNotBlank() } ?: "分享文件-" + System.currentTimeMillis()
                    val progress = pending.copy(name = name, size = info?.second ?: 0L)
                    fun report(bytes: Long) {
                        staging.update { all -> all.map { if (it.id == id) progress.copy(sent = bytes) else it } }
                    }
                    report(0)
                    val job = currentCoroutineContext()
                    var last = 0L
                    resolver.openInputStream(uri)?.use { input ->
                        UploadStaging.copy(root, name, input, onCopied = { bytes ->
                            val now = android.os.SystemClock.elapsedRealtime()
                            if (now - last >= 100) { report(bytes); last = now }
                        }) { job.ensureActive() }
                    } ?: error("无法读取文件，请重新分享")
                }
                if (!isCurrent(pending) || file.length() == 0L) {
                    withContext(Dispatchers.IO) { UploadStaging.remove(root, file.path) }
                    error("文件为空或登录账号已切换")
                }
                pendingCopy.add(id)
                try {
                    ShareTransport.submit(ShareTask(id, file.name, file.path, file.length(), owner, base, realm))
                } catch (e: Exception) {
                    pendingCopy.remove(id)
                    throw e
                }
            } finally {
                staging.update { all -> all.filterNot { it.id == id } }
            }
        }
    }

    private suspend fun control(op: String, id: String) {
        try { ShareTransport.control(op, id) }
        catch (e: CancellationException) { throw e }
        catch (e: Exception) {
            pendingCopy.remove(id)
            reportError(e.message ?: "任务操作失败")
        }
    }

    fun start(id: String) {
        val item = tasks.value.firstOrNull { it.id == id && isCurrent(it) } ?: return
        pendingCopy.add(id)
        scope.launch { control(if (item.state == "失败") "transfer_retry" else "transfer_resume", id) }
    }

    fun pause(id: String) { scope.launch { control("transfer_pause", id) } }
    fun cancelAll() {
        pendingCopy.clear()
        tasks.value.filter { it.running && it.state != "正在暂存" }.forEach { pause(it.id) }
    }
    suspend fun remove(id: String) {
        pendingCopy.remove(id)
        val task = tasks.value.firstOrNull { it.id == id }
        if (task != null && (task.running || task.state == "已暂停")) {
            control("transfer_cancel", id)
        }
        control("transfer_remove", id)
    }

    fun consume(value: String) { messages.compareAndSet(value, "") }
    fun reportError(message: String) { messages.value = message }

    fun copy(text: String) {
        context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("FileSync 快传链接", text))
    }
}
