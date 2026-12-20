package com.sunyuanling.filesync

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.sunyuanling.filesync.core.DevicePairing
import com.sunyuanling.filesync.core.BackendState
import org.json.JSONObject
import com.sunyuanling.filesync.core.NodeSelector
import com.sunyuanling.filesync.core.SyncCore
import com.sunyuanling.filesync.network.NodeFailover
import com.sunyuanling.filesync.network.Request
import com.sunyuanling.filesync.share.*
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.first
import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.io.RandomAccessFile
import java.net.ServerSocket
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger

@RunWith(AndroidJUnit4::class)
class QuickShareDeviceTest {
    @Test fun rustSelectorAndRealEndpointFailover() = runBlocking {
        val host = AppConfig.server; val port = AppConfig.port; val https = AppConfig.isHttps; val route = AppConfig.routePath
        val backups = NodeFailover.backups; val enabled = NodeFailover.enabled
        Fixture().use { primary -> Fixture().use { backup ->
            try {
                AppConfig.server = "127.0.0.1"; AppConfig.port = primary.port; AppConfig.isHttps = false; AppConfig.routePath = ""
                NodeFailover.enabled = true; NodeFailover.backups = backup.base
                NodeFailover.checkNow()
                assertEquals(primary.base, AppConfig.getBaseUrl())
                primary.close()
                NodeFailover.checkNow()
                assertEquals(backup.base, AppConfig.getBaseUrl())
                val rows = listOf(NodeSelector.Health("old", false, 1, "a"), NodeSelector.Health("other", true, 1, "b"), NodeSelector.Health("same", true, 10, "a"))
                assertEquals("same", NodeSelector.select(NodeSelector.Input("old", true, "a", rows)))
                assertNull(NodeSelector.select(NodeSelector.Input("old", false, "a", rows)))
            } finally {
                AppConfig.server = host; AppConfig.port = port; AppConfig.isHttps = https; AppConfig.routePath = route
                NodeFailover.backups = backups; NodeFailover.enabled = enabled
            }
        } }
    }

    @Test fun rustPlannerUploadsAcrossTwoPathsAndRetriesCompletion() = runBlocking {
        assertTrue("设备必须加载 Rust JNI", SyncCore.available)
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        org.junit.Assume.assumeTrue(context.packageName == "com.sunyuanling.filesync.runtime.meshtest")
        val file = File.createTempFile("quick-share-multipath-test", ".bin", context.cacheDir)
        file.outputStream().use { out -> val block = ByteArray(8192) { (it % 251).toByte() }; repeat(5120) { out.write(block) } }
        val received = ConcurrentHashMap<Long, Int>()
        val completeCalls = AtomicInteger()
        Fixture(file, received, completeCalls).use { main ->
            Fixture(file, received, completeCalls).use { second ->
                Fixture(file, received, completeCalls, "other-backend").use { other ->
                    val id = java.util.UUID.randomUUID().toString()
                    // 先保存备用入口，任务只携带主地址。重复地址不得造成重复传输。
                    val previous = BackendState.call("network").optString("backups")
                    fun backups(value: String) {
                        BackendState.call("network_set", JSONObject().put("name", "backups").put("value", value))
                    }
                    // 走真实队列，使用纯测试身份。匿名分享探测与分片上传共用回环服务。
                    fun call(op: String): JSONObject {
                        val request = JSONObject().put("op", op).put("id", id).put("kind", "quick")
                            .put("device", "fixture").put("account", "fixture").put("token", "test-only")
                            .put("base", main.base).put("path", file.path).put("total", file.length())
                            .put("name", file.name).put("use_saved_nodes", true)
                            .put("extra", JSONObject().put("owner", 1).put("realm", main.base))
                        val reply = context.contentResolver.call(DevicePairing.uri(context), "transfer", request.toString(), null)
                        val result = JSONObject(requireNotNull(reply?.getString("response")))
                        check(!result.has("error")) { result.optString("error") }
                        return result
                    }
                    fun snapshot(): JSONObject {
                        val list = call("transfer_list").getJSONArray("tasks")
                        return (0 until list.length()).map { list.getJSONObject(it) }.first { it.getString("id") == id }
                    }
                    try {
                        // 上次测试若因系统超时退出，隔离包仍可能有属于旧回环端口的任务。先显式结束旧测试会话。
                        backups(listOf(main.base, second.base, second.base + "/", other.base).joinToString("\n"))
                        call("transfer_logout")
                        call("transfer_add")
                        val result = withTimeout(90_000) {
                            var row = snapshot()
                            while (row.getString("state") in setOf("queued", "running")) {
                                delay(100)
                                row = snapshot()
                            }
                            assertEquals(row.optString("error"), "completed", row.optString("state"))
                            row.getJSONObject("result")
                        }
                        assertEquals("fixture-share", result.getString("share_code"))
                        assertTrue("主线路必须实际收到分片", main.chunks.get() > 0)
                        assertTrue("第二线路必须实际收到分片", second.chunks.get() > 0)
                        assertEquals("其他后端不得收到分片", 0, other.chunks.get())
                        assertEquals(41943040L, covered(received))
                        assertTrue("完成响应丢失必须重试", completeCalls.get() >= 2)
                        val choices = result.getJSONArray("entry_candidates")
                        val urls = (0 until choices.length()).map { choices.getString(it) }
                        assertTrue(urls.containsAll(listOf(main.base, second.base)))
                        assertEquals(urls.size, urls.distinct().size)
                    } finally {
                        runCatching { call("transfer_cancel") }
                        runCatching { call("transfer_remove") }
                        backups(previous)
                        file.delete()
                    }
                }
            }
        }
    }

    @Test fun realServerQuickShareHistoryAndDownload() = runBlocking {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val owner = QuickShareController.account()
        val id = java.util.UUID.randomUUID().toString()
        val file = File(context.cacheDir, "android-quick-share-test-${System.currentTimeMillis()}.txt")
        val expected = "Android 快传真实上传校验 ${System.nanoTime()}".toByteArray()
        file.writeBytes(expected)
        var link: ShareLink? = null
        try {
            val base = AppConfig.getBaseUrl()
            ShareTransport.submit(ShareTask(id, file.name, file.path, file.length(), owner, base, AppConfig.getConfiguredBaseUrl()))
            val finished = withTimeout(90_000) {
                QuickShareController.tasks.first { rows -> rows.any { it.id == id && !it.running } }.first { it.id == id }
            }
            link = requireNotNull(finished.result)
            val url = link.url(base)
            withContext(Dispatchers.IO) {
                Request.client.newCall(okhttp3.Request.Builder().url(url).build()).execute().use {
                    assertEquals(200, it.code); assertArrayEquals(expected, it.body!!.bytes())
                }
            }
            val page = ShareTransport.history(1)
            assertTrue(page.list.orEmpty().any { it.share_code == link.share_code && it.is_quick_share })
        } finally {
            file.delete()
            link?.let { ShareTransport.revoke(it.share_code) }
            QuickShareController.remove(id)
        }
    }

    private companion object {
        /** 自适应调度允许区间重传。按覆盖范围验收，避免固定分片数掩盖缺口。 */
        fun covered(parts: Map<Long, Int>): Long {
            var end = 0L
            for ((offset, size) in parts.toSortedMap()) {
                if (offset > end) break
                end = maxOf(end, offset + size)
            }
            return end
        }
    }

    /** 两条独立 TCP 入口共享会话位图，逐片核对真实文件内容；第三入口模拟另一个后端。 */
    private class Fixture(val expected: File? = null, val received: ConcurrentHashMap<Long, Int> = ConcurrentHashMap(),
        val completes: AtomicInteger = AtomicInteger(), val backend: String = "fixture-backend") : AutoCloseable {
        val server = ServerSocket(0, 64, java.net.InetAddress.getByName("127.0.0.1"))
        val port = server.localPort
        val base = "http://127.0.0.1:$port"
        val chunks = AtomicInteger()
        private val pool = Executors.newCachedThreadPool()
        init { pool.submit { while (!server.isClosed) runCatching { val socket = server.accept(); pool.submit {
            socket.use {
                socket.soTimeout = 20_000
                val input = socket.getInputStream().buffered()
                fun line(): String {
                    val bytes = java.io.ByteArrayOutputStream()
                    while (true) { val v = input.read(); if (v < 0 || v == 10) break; if (v != 13) bytes.write(v) }
                    return bytes.toString("UTF-8")
                }
                val request = line(); val headers = mutableMapOf<String, String>()
                while (true) { val value = line(); if (value.isEmpty()) break
                    headers[value.substringBefore(':').lowercase()] = value.substringAfter(':').trim() }
                val body = ByteArray(headers["content-length"]?.toIntOrNull() ?: 0)
                var pos = 0; while (pos < body.size) { val n = input.read(body, pos, body.size - pos); if (n < 0) error("请求体不完整"); pos += n }
                val path = request.split(' ')[1]
                if (path.endsWith("/share-link/download/fixture-share")) {
                    check(headers["range"] == "bytes=0-0" && "token" !in headers && "device-id" !in headers)
                    socket.getOutputStream().apply {
                        write(("HTTP/1.1 206 Partial Content\r\nContent-Length: 1\r\nConnection: close\r\n" +
                            "Content-Disposition: attachment\r\nContent-Range: bytes 0-0/41943040\r\n\r\n").toByteArray())
                        write(0)
                    }
                    return@use
                }
                val data: String = when {
                    path.contains("/ping") || path.contains("/speedtest/") -> """{"status":"ok","node":"$backend"}"""
                    path.contains("/upload/init") -> {
                        val obj = Request.json.parseToJsonElement(body.decodeToString()).jsonObject
                        check(obj["quick_share"]?.jsonPrimitive?.boolean == true)
                        val size = obj.getValue("total_size").jsonPrimitive.long
                        """{"upload_id":"fixture-upload","streaming":true,"total_size":$size,"missing":[[0,$size]]}"""
                    }
                    path.contains("/upload/chunk") -> {
                        val offset = path.substringAfter("offset=").substringBefore('&').toLong()
                        if (expected != null) {
                            val actual = ByteArray(body.size)
                            RandomAccessFile(expected, "r").use { raf -> raf.seek(offset); raf.readFully(actual) }
                            check(body.contentEquals(actual)) { "分片内容不匹配" }
                        }
                        Thread.sleep(150); chunks.incrementAndGet(); received.merge(offset, body.size) { a, b -> maxOf(a, b) }
                        """{"length":${body.size},"received_bytes":${covered(received)},"complete":${covered(received)==41943040L}}"""
                    }
                    path.contains("/upload/complete") -> {
                        if (completes.incrementAndGet() == 1) return@use
                        check(covered(received) == 41943040L)
                        """{"share_code":"fixture-share","temp_name":"tmp","file_name":"fixture.bin","file_size":41943040,"expire_time":"2099-01-01T00:00:00Z","url_path":"/v1/file/share-link/download/fixture-share"}"""
                    }
                    else -> "null"
                }
                val response = """{"code":200,"message":"ok","data":$data}""".toByteArray()
                socket.getOutputStream().apply {
                    write("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: ${response.size}\r\nConnection: close\r\n\r\n".toByteArray()); write(response); flush()
                }
            }
        } } } }
        override fun close() { server.close(); pool.shutdownNow() }
    }
}
