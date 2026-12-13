package com.sunyuanling.filesync.core

import android.os.SystemClock.elapsedRealtime
import android.util.Log
import com.sunyuanling.filesync.api.file.ChunkedUploader
import com.sunyuanling.filesync.network.Request
import kotlinx.coroutines.*
import kotlinx.coroutines.channels.Channel
import okhttp3.Call
import okhttp3.Callback
import okhttp3.HttpUrl
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.Request as HttpRequest
import okhttp3.Response
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.util.UUID
import java.util.concurrent.TimeUnit
import kotlin.coroutines.resumeWithException

/** 复用上传的节点池和 Rust planner。只有调度协程接触原生句柄和目标文件。 */
object CoreDownloader {
    private const val TAG = "CoreDownloader"
    private const val MAX_PENDING = 8
    private const val SMALL_FILE = 1024 * 1024L
    private val client = Request.client.newBuilder()
        .followRedirects(false)
        .dispatcher(okhttp3.Dispatcher().apply { maxRequestsPerHost = MAX_PENDING })
        .build()

    private val verifyClient = client.newBuilder().readTimeout(5, TimeUnit.MINUTES).build()
    private data class Result(val task: JSONObject, val report: JSONObject, val bytes: ByteArray? = null)

    suspend fun download(
        url: String,
        targetPath: String,
        totalSizeHint: Long = 0,
        onProgress: (Long, Long, Long) -> Unit = { _, _, _ -> },
        nodes: List<ChunkedUploader.PlannerNode> = ChunkedUploader.buildNodePool(url.toHttpUrl().toString().substringBefore("/v1/file/download")),
        onHistory: (Int) -> Unit = {},
        onVerifying: () -> Unit = {},
    ): String = withContext(Dispatchers.IO) {
        val id = UUID.randomUUID().toString()
        val sessionUrl = url.toHttpUrl().newBuilder().addQueryParameter("session_id", id).addQueryParameter("receipt", "1").build()
        val target = File(targetPath)
        target.parentFile?.mkdirs()
        val part = File("$targetPath.$id.part")
        val started = elapsedRealtime()
        // 先建立一次下载历史，再并发复用该 session，避免冷启动重复插入。
        val probe = HttpRequest.Builder().url(sessionUrl).header("X-Download-Init", "1").header("Range", "bytes=0-0")
            .header("Accept-Encoding", "identity").build()
        val total = execute(probe, 20000) { r ->
            val range = r.header("Content-Range")
            if (r.code == 206 || r.code == 416) {
                val history = r.header("X-History-ID")?.toIntOrNull() ?: throw IOException("服务端未建立下载会话")
                onHistory(history)
            }
            when {
                r.code == 416 && range == "bytes */0" -> 0L
                r.code == 206 && range?.startsWith("bytes 0-0/") == true && r.body.contentLength() == 1L && r.body.bytes().size == 1 ->
                    range.substringAfter('/').toLong()
                else -> throw IOException("下载探测失败 HTTP ${r.code}，请检查登录状态与 Range 支持")
            }
        }
        var published = false
        try {
            if (total < 0) throw IOException("无效文件大小")
            if (totalSizeHint > 0 && totalSizeHint != total) throw IOException("文件大小已变化，请刷新列表")
            check(FileCore.preallocate(part.path, total) == FileCore.OK) { "预分配失败，请检查存储空间和权限" }
            onProgress(0, total, 0)
            if (total > 0) {
                val base = sessionUrl.toString().substringBefore("/v1/file/download")
                require(nodes.first().url.trimEnd('/') == base.trimEnd('/'))
                val endpoints = if (total <= SMALL_FILE) nodes.take(1) else nodes
                transfer(endpoints, id, sessionUrl, total, part, onProgress)
            }
            currentCoroutineContext().ensureActive()
            FileCore.evict(part.path)
            val received = elapsedRealtime()
            check(part.length() == total) { "文件长度不符" }
            onVerifying()
            val hash = SyncCore.fileHashHex(part) ?: throw IOException("BLAKE3 计算失败")
            receipt(sessionUrl, id, total, "verify", hash)
            currentCoroutineContext().ensureActive()
            withContext(NonCancellable) {
                check(FileCore.move(part.path, target.absolutePath) == FileCore.OK) { "文件发布失败" }
                published = true
                receipt(sessionUrl, id, total, "completed", hash)
            }
            Log.i(TAG, "bytes=$total transferMs=${received-started} hashAndMoveMs=${elapsedRealtime()-received}")
            onProgress(total, total, 0)
            hash
        } catch (e: Exception) {
            if (!published) withContext(NonCancellable) {
                val event = if (e is CancellationException) "cancelled" else "failed"
                runCatching { receipt(sessionUrl, id, total, event) }
            }
            throw e
        } finally {
            FileCore.evict(part.path)
            part.delete()
        }
    }

    // verify 比对服务端源文件；只有本地文件成功发布后才能发送 completed。
    private suspend fun receipt(url: HttpUrl, id: String, size: Long, event: String, hash: String = "") {
        val data = JSONObject().put("session_id", id).put("event", event).put("size", size).put("hash", hash)
        val request = HttpRequest.Builder()
            .url(url.newBuilder().query(null).addPathSegment("receipt").build())
            .header("Token", url.queryParameter("token").orEmpty())
            .header("Device-Id", url.queryParameter("device_id").orEmpty())
            .post(data.toString().toRequestBody("application/json".toMediaType())).build()
        val attempts = if (event == "completed") 3 else 1
        repeat(attempts) { attempt ->
            try {
                execute(request, if (event == "verify") 300000 else 8000) { response ->
                    if (response.code == 422) throw IOException("文件 BLAKE3 校验不一致")
                    if (response.code == 409) throw IOException("下载会话失效或源文件已变化")
                    if (!response.isSuccessful || JSONObject(response.body.string()).optInt("code") != 200)
                        throw IOException("下载确认失败 HTTP " + response.code)
                }
                return
            } catch (e: IOException) {
                if (attempt + 1 == attempts) {
                    if (event == "completed") throw IOException("文件已保存，服务端未确认完成", e)
                    throw e
                }
                delay(400L * (attempt + 1))
            }
        }
    }

    private suspend fun transfer(
        nodes: List<ChunkedUploader.PlannerNode>, id: String, session: HttpUrl,
        total: Long, part: File, progress: (Long, Long, Long) -> Unit
    ) = coroutineScope {
        val input = JSONObject().put("total_size", total).put("main_node", nodes.first().id)
            .put("now_ms", System.currentTimeMillis()).put("nodes", JSONArray(nodes.map {
                JSONObject().put("id", it.id).put("url", it.url.trimEnd('/')).put("parent", it.parent)
            }))
        if (total > SMALL_FILE) {
            SyncPlanner.downloadState()?.let { state ->
                runCatching { JSONObject(state) }.getOrNull()?.let { input.put("state", it) }
            }
        }
        val handle = SyncPlanner.newPlanner(input.toString())
        check(handle != 0L) { "下载调度器初始化失败" }
        val results = Channel<Result>(MAX_PENDING)
        val primary = async(start = CoroutineStart.LAZY) {
            if (total <= SMALL_FILE) return@async null
            try { identify(nodes.first().url.trimEnd('/')) }
            catch (e: IOException) { null }
            catch (e: org.json.JSONException) { null }
        }
        var pending = 0
        var done = 0L
        var lastBytes = 0L
        var last = elapsedRealtime()
        try {
            check(SyncPlanner.resume(handle, id, "[[0,$total]]"))
            while (true) {
                ensureActive()
                val task = if (pending < MAX_PENDING) JSONObject(checkNotNull(SyncPlanner.next(handle))) else null
                when (task?.getString("type")) {
                    "done" -> {
                        check(done == total) { "下载覆盖不完整 $done/$total" }
                        if (total > SMALL_FILE) {
                            SyncPlanner.export(handle)?.let(SyncPlanner::saveDownloadState)
                        }
                        coroutineContext.cancelChildren()
                        break
                    }
                    "failed" -> throw IOException(task.optString("reason"))
                    "recover" -> { delay(task.getLong("after_ms")); continue }
                    "probe", "chunk" -> {
                        pending++
                        launch { results.send(fetch(task, session, total, primary)) }
                        continue
                    }
                    "wait", null -> if (pending == 0) { delay(50); continue }
                    else -> error("下载调度器状态异常")
                }
                val result = results.receive()
                pending--
                val data = result.bytes
                if (data != null) {
                    if (SyncPlanner.nativeInFlight(handle, result.task.getLong("seq")) != 1) continue
                    val offset = result.task.getLong("offset")
                    val rc = FileCore.writeRange(part.path, offset, data)
                    if (rc != FileCore.OK) throw IOException("写入失败 ${FileCore.describe(rc)}")
                    done += data.size
                    val now = elapsedRealtime()
                    if (now - last >= 250) {
                        progress(done, total, (done - lastBytes) * 1000 / (now - last))
                        last = now
                        lastBytes = done
                    }
                }
                check(SyncPlanner.report(handle, result.report.toString())) { "调度反馈失败" }
            }
        } finally {
            SyncPlanner.free(handle)
        }
    }

    private suspend fun identify(base: String): String =
        execute(HttpRequest.Builder().url("$base/v1/ping").build(), 4000) {
            if (it.code != 200) throw IOException()
            JSONObject(it.body.string()).getJSONObject("data").getString("node")
        }

    private suspend fun fetch(task: JSONObject, session: HttpUrl, total: Long, primary: Deferred<String?>): Result {
        val base = task.getString("url")
        val count = task.getInt("bytes")
        val report = JSONObject().put("bytes", count)
        val probe = task.getString("type") == "probe"
        val start = elapsedRealtime()
        var failure = "chunk_congested"
        try {
            if (probe) {
                val kind = task.getString("kind")
                report.put("node", task.getString("node")).put("kind", kind)
                val backend = if (task.getString("node") == "active") primary.await() else identify(base)
                if (backend.isNullOrBlank() || backend == "unknown" || backend != primary.await()) throw IOException()
                val tick = if (kind == "tiny") start else elapsedRealtime()
                if (kind == "throughput") {
                    val req = HttpRequest.Builder().url("$base/v1/net/speedtest/download?bytes=$count")
                        .header("Token", session.queryParameter("token").orEmpty())
                        .header("Accept-Encoding", "identity").build()
                    execute(req, 6000) {
                        if (it.code != 200 || it.body.contentLength() != count.toLong()) throw IOException()
                        it.body.source().skip(count.toLong())
                    }
                }
                return Result(task, report.put("type", "probe_ok").put("backend_node", backend)
                    .put("elapsed_ms", (elapsedRealtime() - tick).coerceAtLeast(1)))
            }
            val offset = task.getLong("offset")
            val end = offset + count - 1
            report.put("seq", task.getLong("seq"))
            val endpoint = (base + "/v1/file/download").toHttpUrl().newBuilder()
                .encodedQuery(session.encodedQuery).build()
            val req = HttpRequest.Builder().url(endpoint)
                .header("Range", "bytes=$offset-$end").header("Accept-Encoding", "identity").build()
            val data = execute(req, task.getLong("timeout_ms")) { r ->
                if (r.code != 206 || r.header("Content-Range") != "bytes $offset-$end/$total" ||
                    r.body.contentLength() != count.toLong()) {
                    failure = if (r.code >= 500) "chunk_unavailable" else "chunk_data_error"
                    throw IOException("Range 响应异常 HTTP ${r.code}")
                }
                r.body.bytes()
            }
            return Result(task, report.put("type", "chunk_ok")
                .put("elapsed_ms", (elapsedRealtime() - start).coerceAtLeast(1)), data)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            currentCoroutineContext().ensureActive()
            return Result(task, report.put("type", if (probe) "probe_failed" else failure))
        }
    }

    private suspend fun <T> execute(request: HttpRequest, timeout: Long, read: (Response) -> T): T =
        suspendCancellableCoroutine { continuation ->
            val call = (if (timeout > 30000) verifyClient else client).newCall(request)
            call.timeout().timeout(timeout, TimeUnit.MILLISECONDS)
            continuation.invokeOnCancellation { call.cancel() }
            call.enqueue(object : Callback {
                override fun onFailure(call: Call, e: IOException) = continuation.resumeWithException(e)
                override fun onResponse(call: Call, response: Response) {
                    val result = runCatching { response.use(read) }
                    continuation.resumeWith(result)
                }
            })
        }
}
