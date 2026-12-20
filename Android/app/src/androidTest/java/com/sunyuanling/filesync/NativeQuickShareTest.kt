package com.sunyuanling.filesync

import androidx.test.platform.app.InstrumentationRegistry
import com.sunyuanling.filesync.core.DevicePairing
import com.sunyuanling.filesync.share.ShareTransport
import com.sunyuanling.filesync.util.UploadStaging
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.net.ServerSocket
import java.net.Socket
import java.util.UUID
import java.io.File
import kotlin.concurrent.thread

/** 仅连接进程内回环服务，不读登录态，不操作其他任务。 */
class NativeQuickShareTest {
    private val bytes = "分享内容".encodeToByteArray()
    @Volatile private var checked = false
    @Volatile private var revoked = false
    @Volatile private var received = false
    private val link = JSONObject("""{"share_code":"sample","temp_name":"tmp","file_name":"测试.txt","expire_time":"2099-01-01T00:00:00Z","url_path":"/v1/file/share-link/download/sample","is_quick_share":true}""").put("file_size", bytes.size)

    @Test fun shareAndRevoke() {
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        org.junit.Assume.assumeTrue(ctx.packageName == "com.sunyuanling.filesync.runtime.meshtest")
        val id = UUID.randomUUID().toString()
        val root = File(ctx.noBackupFilesDir, "client_core/quick-share")
        val file = UploadStaging.copy(root, "测试.txt", bytes.inputStream(), {}) {}
        ServerSocket(0, 16, java.net.InetAddress.getByName("127.0.0.1")).use { server ->
            val base = "http://127.0.0.1:${server.localPort}"
            thread(isDaemon = true) {
                while (!server.isClosed) {
                    val socket = runCatching { server.accept() }.getOrNull() ?: break
                    thread(isDaemon = true) { socket.use { runCatching { handle(it) } } }
                }
            }
            fun call(op: String): JSONObject {
                val request = JSONObject().put("op", op).put("id", id).put("kind", "quick")
                    .put("base", base).put("server_id", base).put("account", "fixture").put("token", "test-only")
                    .put("device", "fixture").put("path", file.path).put("name", file.name).put("total", bytes.size)
                    .put("extra", JSONObject().put("owner", 1).put("realm", base).put("page", 1).put("share_code", "sample"))
                val reply = ctx.contentResolver.call(DevicePairing.uri(ctx), "transfer", request.toString(), null)
                val value = JSONObject(requireNotNull(reply?.getString("response")))
                check(!value.has("error")) { value.optString("error") }
                return value
            }
            fun snapshot() = call("transfer_list").getJSONArray("tasks").let { rows ->
                (0 until rows.length()).map { rows.getJSONObject(it) }.first { it.optString("id") == id }
            }.let { requireNotNull(ShareTransport.snapshot(it)) }
            try {
                call("transfer_add")
                val deadline = android.os.SystemClock.elapsedRealtime() + 45_000
                while (snapshot().running && android.os.SystemClock.elapsedRealtime() < deadline) Thread.sleep(100)
                val task = snapshot()
                assertEquals(task.error, "已完成", task.state)
                assertEquals("$base/v1/file/share-link/download/sample", task.result?.url(task.base))
                assertTrue(received && checked)
                assertEquals(1, call("quick_list").getInt("total"))
                call("quick_revoke")
                assertTrue(revoked)
                assertEquals(2, snapshot().result?.status)
                assertFalse(file.exists())
            } finally {
                runCatching { call("transfer_remove") }
                UploadStaging.remove(root, file.path)
            }
        }
    }

    private fun handle(socket: Socket) {
        socket.soTimeout = 5000
        val input = socket.getInputStream().buffered()
        fun line() = buildString {
            while (length < 8192) {
                val b = input.read()
                if (b < 0 || b == 10) break
                if (b != 13) append(b.toChar())
            }
        }
        val path = line().split(' ')[1].substringBefore('?')
        val headers = generateSequence { line().takeIf { it.isNotEmpty() } }.associate {
            it.substringBefore(':').lowercase() to it.substringAfter(':').trim()
        }
        val out = socket.getOutputStream()
        if (path == "/v1/file/share-link/download/sample") {
            check(headers["range"] == "bytes=0-0" && "token" !in headers && "device-id" !in headers)
            checked = true
            out.write(("HTTP/1.1 206 Partial Content\r\nContent-Length: 1\r\nConnection: close\r\n" +
                "Content-Disposition: attachment; filename=测试.txt\r\nContent-Range: bytes 0-0/${bytes.size}\r\n\r\n").encodeToByteArray())
            out.write(bytes[0].toInt())
            out.flush()
            return
        }
        val body = ByteArray(headers["content-length"]?.toInt() ?: 0)
        java.io.DataInputStream(input).readFully(body)
        val data = when (path) {
            "/v1/file/upload/init" -> {
                check(JSONObject(body.decodeToString()).getBoolean("quick_share"))
                JSONObject("""{"upload_id":"fixture","streaming":true,"total_size":${bytes.size},"missing":[[0,${bytes.size}]]}""")
            }
            "/v1/file/upload/chunk" -> {
                received = bytes.contentEquals(body)
                JSONObject().put("length", body.size).put("received_bytes", body.size).put("complete", true)
            }
            "/v1/file/upload/complete" -> link
            "/v1/file/share-link/list" -> JSONObject().put("list", org.json.JSONArray().put(link)).put("total", 1)
            "/v1/file/share-link/revoke" -> {
                revoked = JSONObject(body.decodeToString()).getString("share_code") == "sample"
                JSONObject()
            }
            else -> JSONObject()
        }
        val reply = JSONObject().put("code", 200).put("message", "ok").put("data", data).toString().encodeToByteArray()
        out.write("HTTP/1.1 200 OK\r\nContent-Length: ${reply.size}\r\nConnection: close\r\n\r\n".encodeToByteArray())
        out.write(reply)
        out.flush()
    }
}
