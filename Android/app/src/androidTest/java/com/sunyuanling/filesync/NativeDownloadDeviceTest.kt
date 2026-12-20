package com.sunyuanling.filesync

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.sunyuanling.filesync.core.DevicePairing
import com.sunyuanling.filesync.core.SyncCore
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.UUID
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

/** 通过真实 Binder 和独立进程执行下载，无需访问应用当前登录状态。 */
internal class FixtureDownload(private val base: String, private val target: File, name: String, nodes: JSONArray = JSONArray()) {
    private val ctx = InstrumentationRegistry.getInstrumentation().targetContext
    private val id = UUID.randomUUID().toString()
    private fun call(op: String, request: JSONObject = JSONObject()): JSONObject {
        val reply = ctx.contentResolver.call(DevicePairing.uri(ctx), "transfer",
            request.put("op", op).put("id", id).toString(), null)
        val result = JSONObject(requireNotNull(reply?.getString("response")))
        check(!result.has("error")) { result.optString("error") }
        return result
    }

    init {
        call("transfer_add", JSONObject().put("kind", "download").put("name", name)
            .put("path", target.absolutePath).put("remote", "/fixture").put("base", base)
            .put("token", "loopback-only").put("device", "runtime-probe")
            .put("account", "download-fixture").put("nodes", nodes))
    }

    fun awaitDone(): JSONObject {
        val start = android.os.SystemClock.elapsedRealtime()
        while (android.os.SystemClock.elapsedRealtime() - start < 55000) {
            val tasks = call("transfer_list").getJSONArray("tasks")
            for (i in 0 until tasks.length()) {
                val t = tasks.getJSONObject(i)
                if (t.getString("id") != id) continue
                when (t.getString("state")) {
                    "completed" -> return t
                    "failed", "cancelled" -> error(t.optString("error"))
                }
            }
            Thread.sleep(75)
        }
        error("下载超时")
    }

    fun pause() { call("transfer_pause") }
    fun resume() { call("transfer_resume") }
    fun close() {
        runCatching { call("transfer_cancel") }
        call("transfer_remove")
    }
}

@RunWith(AndroidJUnit4::class)
class NativeDownloadDeviceTest {
    private val data = ByteArray(3 * 1024 * 1024 + 17) { (it * 31).toByte() }
    private val reads = AtomicInteger()
    @Volatile private var expectedHash = ""
    @Volatile private var damaged = false

    private fun serve(socket: Socket) = socket.use {
        it.soTimeout = 8000
        val reader = it.getInputStream().bufferedReader(Charsets.US_ASCII)
        val line = reader.readLine() ?: return@use
        val headers = generateSequence { reader.readLine() }.takeWhile { h -> h.isNotEmpty() }
            .associate { h -> h.substringBefore(':').lowercase() to h.substringAfter(':').trim() }
        val out = it.getOutputStream()
        fun send(code: Int, bytes: ByteArray, fields: String = "") {
            out.write("HTTP/1.1 $code Status\r\nConnection: close\r\nContent-Length: ${bytes.size}\r\n$fields\r\n".toByteArray())
            out.write(bytes)
        }
        if (headers["token"] != "loopback-only" || headers["device-id"] != "runtime-probe") {
            send(401, byteArrayOf())
        } else if (line.startsWith("POST /v1/file/download/receipt ")) {
            val chars = CharArray(headers.getValue("content-length").toInt())
            var n = 0
            while (n < chars.size) {
                val count = reader.read(chars, n, chars.size - n)
                check(count > 0)
                n += count
            }
            val body = JSONObject(String(chars))
            if (body.optString("event") == "verify" && body.optString("hash") != expectedHash)
                send(422, byteArrayOf())
            else send(200, """{"code":200}""".toByteArray())
        } else if (line.startsWith("GET /v1/file/download?")) {
            val range = headers.getValue("range").removePrefix("bytes=").split("-")
            val start = range[0].toInt()
            val end = range[1].toInt()
            val body = data.copyOfRange(start, end + 1)
            if (headers["x-download-init"] == null) {
                reads.incrementAndGet()
                Thread.sleep(180)
                if (damaged) body[0] = (body[0].toInt() xor 1).toByte()
            }
            send(206, body, "Content-Range: bytes $start-$end/${data.size}\r\nX-History-ID: 531\r\n")
        } else send(404, byteArrayOf())
    }

    @Test fun rangePauseResumeAndVerify() {
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        assumeTrue(ctx.packageName == "com.sunyuanling.filesync.runtime.meshtest")
        val saved = File.createTempFile("download", ".bin", ctx.cacheDir)
        val pool = Executors.newFixedThreadPool(10)
        try {
            saved.writeBytes(data)
            expectedHash = requireNotNull(SyncCore.fileHashHex(saved))
            saved.writeText("keep")
            ServerSocket(0, 16, InetAddress.getByName("127.0.0.1")).use { server ->
                thread(isDaemon = true) {
                    while (!server.isClosed) {
                        val socket = runCatching { server.accept() }.getOrNull() ?: break
                        pool.execute { runCatching { serve(socket) } }
                    }
                }
                val base = "http://127.0.0.1:${server.localPort}"
                val task = FixtureDownload(base, saved, "文件 01.bin")
                try {
                    for (i in 0 until 1000) { if (reads.get() > 0) break else Thread.sleep(10) }
                    assertTrue(reads.get() > 0)
                    task.pause()
                    Thread.sleep(350)
                    assertEquals("keep", saved.readText())
                    task.resume()
                    assertEquals(531, task.awaitDone().getJSONObject("result").getInt("history_id"))
                    assertArrayEquals(data, saved.readBytes())
                } finally { task.close() }
                damaged = true
                saved.writeText("keep")
                val bad = FixtureDownload(base, saved, "damaged.bin")
                try {
                    val error = runCatching { bad.awaitDone() }.exceptionOrNull()
                    assertTrue(error?.message.orEmpty(), error?.message?.contains("BLAKE3") == true)
                    assertEquals("keep", saved.readText())
                } finally { bad.close() }
            }
        } finally { pool.shutdownNow(); saved.delete() }
    }
}
