package com.sunyuanling.filesync

import android.content.Context
import androidx.test.platform.app.InstrumentationRegistry
import com.sunyuanling.filesync.core.DevicePairing
import com.sunyuanling.filesync.core.SyncCore
import com.sunyuanling.filesync.service.SyncPowerPolicy
import com.sunyuanling.filesync.sync.SyncEngine
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.io.File
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.UUID
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.concurrent.thread

class NativeSyncDeviceTest {
    private val ctx: Context get() = InstrumentationRegistry.getInstrumentation().targetContext.also {
        check(it.packageName in setOf("com.sunyuanling.filesync.meshtest", "com.sunyuanling.filesync.runtime.meshtest"))
    }

    @Test fun independentService() = runBlocking {
        org.junit.Assume.assumeTrue(InstrumentationRegistry.getArguments().getString("independent") == "true")
        val exempt = SyncPowerPolicy.exempt(ctx)
        val client = requireNotNull(ctx.contentResolver.acquireUnstableContentProviderClient(DevicePairing.uri(ctx)))
        val server = Fixture()
        val base = "http://127.0.0.1:" + server.port
        val config = JSONObject().put("device","test-device").put("base",base).put("server_id",base)
            .put("token","test-only").put("interval",60000).put("mappings",JSONArray())
        try {
            val request = JSONObject().put("op","poll").put("config",config)
            val first = SyncEngine.invoke(client, request).getInt("daemon_pid")
            assertNotEquals(android.os.Process.myPid(), first)
            assertNotEquals(client.call("status", null, null)?.getInt("pid"), first)
            assertEquals(first, SyncEngine.invoke(client, request).getInt("daemon_pid"))
            // 暂停自动同步不能影响手动队列。两个入口必须命中同一个独立进程。
            SyncEngine.invoke(client, JSONObject().put("op","stop"))
            val reply = client.call("transfer", """{"op":"transfer_status"}""", null)
            val status = JSONObject(requireNotNull(reply?.getString("response")))
            assertEquals(first, status.getInt("daemon_pid"))
            assertEquals(exempt, SyncPowerPolicy.exempt(ctx))
        } finally {
            try { SyncEngine.invoke(client, JSONObject().put("op","stop")) }
            finally { client.close(); server.close() }
        }
    }

    @Test fun socketWithoutUi() {
        val root = File(ctx.cacheDir, "socket-" + UUID.randomUUID()).apply { check(mkdir()) }
        val server = Fixture()
        val base = "http://127.0.0.1:" + server.port
        val client = requireNotNull(ctx.contentResolver.acquireUnstableContentProviderClient(DevicePairing.uri(ctx)))
        val config = JSONObject().put("device","test-device").put("base",base).put("server_id",base)
            .put("token","test-only").put("interval",60000)
            .put("ws_info",JSONObject().put("deviceName","安卓📱"))
            .put("mappings",JSONArray().put(JSONObject().put("folder_id",7).put("enabled",true).put("local_path",root.path)))
        fun call(op:String) = SyncEngine.invoke(client,JSONObject().put("op",op).put("config",config))
        try {
            call("poll")
            // 等待 Rust 应用并确认消息，期间不轮询界面，也不从 Kotlin 注入事件。
            val deadline = android.os.SystemClock.elapsedRealtime() + 20000
            while (!server.paths.contains("/v1/sync/tasks/808/complete") && android.os.SystemClock.elapsedRealtime() < deadline) Thread.sleep(100)
            assertTrue(server.paths.toString(), File(root,"from-socket").isDirectory)
            assertTrue(server.paths.contains("/v1/sync/tasks/808/complete"))
            call("observe")
            val result = call("ws_poll")
            assertEquals("connected",result.getString("state"))
            assertEquals(1,result.getJSONArray("frames").length())
            assertEquals(1,server.paths.count { it=="/v1/ws/connect" })
            call("ws_detach")
            assertEquals("connected",call("ws_poll").getString("state"))
        } finally {
            try { call("stop") } finally { client.close(); server.close(); root.deleteRecursively() }
        }
    }

    /** 真实 Rust 后台使用共同基线合并两端改动；同一行分叉只能进入待处理目录。 */
    @Test fun concurrentTextMerge() {
        val root = File(ctx.cacheDir, "sync-test-" + UUID.randomUUID()).apply { check(mkdir()) }
        val server = Fixture()
        val client = requireNotNull(ctx.contentResolver.acquireUnstableContentProviderClient(DevicePairing.uri(ctx)))
        val base = "http://127.0.0.1:" + server.port
        val config = JSONObject().put("device","test-device").put("base",base).put("server_id",base)
            .put("token","test-only").put("paired_user","fixture").put("interval",60000)
            .put("mappings",JSONArray().put(JSONObject().put("folder_id",7).put("enabled",true).put("local_path",root.path)))
        fun call(op:String = "poll", event:JSONObject? = null) =
            SyncEngine.invoke(client, JSONObject().put("op",op).put("config",config).put("event",event))
        fun await(label:String, tries:Int=240, test:(JSONObject)->Boolean) {
            repeat(tries) {
                val status=call()
                if(test(status)) return
                Thread.sleep(100)
            }
            error("$label: ${call().optString("message")} ${server.paths.takeLast(8)}")
        }
        fun event(id:Int, type:String, path:String, hash:String="") {
            call("event",JSONObject().put("event","task_created").put("task_id",id).put("task_type",type)
                .put("folder_id",7).put("relative_path",path).put("file_hash",hash))
        }

        fun digest(content: String): String {
            val tmp = File(ctx.cacheDir, UUID.randomUUID().toString())
            return try { tmp.writeText(content); requireNotNull(SyncCore.fileHashHex(tmp)) } finally { tmp.delete() }
        }
        try {
            await("initial scan") { it.optInt("cycles") > 0 }
            val target = File(root, "report.txt")
            val original = "one\ntwo\nthree\n"
            server.download = original.encodeToByteArray()
            event(310, "download", target.name, digest(original))
            // 服务器记录请求时，本轮仍可能在核对本地变更。等待该轮退出，避免提前上传下一次编辑并替换共同基线。
            await("base") { !it.getBoolean("busy") && server.paths.contains("/v1/sync/tasks/310/complete") }
            fun fork(id: Int, baseText: String, local: String, remote: String) {
                val event = JSONObject().put("event","conflict").put("conflict_id",id)
                    .put("folder_id",7).put("relative_path",target.name)
                    .put("server_hash",digest(remote)).put("base_hash",digest(baseText)).put("local_hash",digest(local))
                server.download = remote.encodeToByteArray()
                target.writeText(local)
                call("event",event)
            }
            val merged = "ONE\ntwo\nTHREE\n"
            fork(311, original, "ONE\ntwo\nthree\n", "one\ntwo\nTHREE\n")
            await("merge ack") { !it.getBoolean("busy") && server.paths.contains("/v1/sync/conflicts/311/applied") }
            assertEquals(merged, target.readText())
            assertEquals(merged, server.chunk.decodeToString())
            assertEquals(digest("one\ntwo\nTHREE\n"), server.init.getString("base_hash"))
            val local = "ONE\nleft\nTHREE\n"
            val remote = "ONE\nright\nTHREE\n"
            fork(312, merged, local, remote)
            val pending = File(root, ".syncpending/312/content")
            await("overlap") { pending.exists() && target.isFile && target.readText() == remote }
            assertEquals(local,pending.readText())
            assertFalse(server.paths.contains("/v1/sync/conflicts/312/applied"))
            server.rejectReceipt = true
            call("event",JSONObject().put("event","conflict_resolved").put("conflict_id",312)
                .put("resolution","accept_server").put("server_hash",digest(remote)))
            await("applied") { server.paths.contains("/v1/sync/conflicts/312/applied") }
            assertFalse(pending.parentFile!!.exists())
            // 模拟在清理和上报之间断网，重启后只补回执，不能重传分叉。
            call("stop")
            server.rejectReceipt = false
            await("retry receipt") { server.paths.count { it == "/v1/sync/conflicts/312/applied" } >= 2 }
            assertFalse(pending.parentFile!!.exists())
            assertEquals(remote,target.readText())
        } finally {
            try { call("stop") } finally { client.close();server.close();root.deleteRecursively() }
        }
    }

    @Test fun automaticSync() {
        val root = File(ctx.cacheDir, "sync-test-" + UUID.randomUUID()).apply { check(mkdir()) }
        val server = Fixture()
        val client = requireNotNull(ctx.contentResolver.acquireUnstableContentProviderClient(DevicePairing.uri(ctx)))
        val base = "http://127.0.0.1:" + server.port
        val config = JSONObject().put("device","test-device").put("base",base).put("server_id",base)
            .put("token","test-only").put("paired_user","fixture").put("interval",60000)
            .put("mappings",JSONArray().put(JSONObject().put("folder_id",7).put("enabled",true).put("local_path",root.path)))
        fun call(op:String = "poll", event:JSONObject? = null) =
            SyncEngine.invoke(client, JSONObject().put("op",op).put("config",config).put("event",event))
        fun await(label:String, tries:Int=240, test:(JSONObject)->Boolean) {
            repeat(tries) {
                val status=call()
                if(test(status)) return
                Thread.sleep(100)
            }
            error("$label: ${call().optString("message")} ${server.paths.takeLast(8)}")
        }
        fun event(id:Int, type:String, path:String, hash:String="") {
            call("event",JSONObject().put("event","task_created").put("task_id",id).put("task_type",type)
                .put("folder_id",7).put("relative_path",path).put("file_hash",hash))
        }
        try {
            await("initial scan"){ it.optInt("cycles")>0 && it.optBoolean("watching") && !it.optBoolean("failed") }
            val dir=File(root,"nested").apply { mkdir() }
            val f=File(dir,"中文 file.txt").apply { writeText("one"); writeText("two") }
            await("watch create"){it.optInt("uploads")==1}
            assertEquals("two",server.chunk.decodeToString())
            assertEquals(true,server.init.getBoolean("sync"))
            config.put("token","renewed")
            assertEquals(1,call().getInt("uploads"))
            val firstHash = server.init.getString("file_hash")
            f.writeText("modified")
            await("watch modify"){it.optInt("uploads")==2}
            assertEquals(firstHash,server.init.getString("base_hash"))
            assertTrue(server.renewed)
            val renamed=File(dir,"renamed.txt")
            check(f.renameTo(renamed))
            await("rename"){ it.optInt("uploads")==3 && server.deletes.contains("nested/中文 file.txt") }
            check(renamed.delete())
            await("delete"){server.deletes.contains("nested/renamed.txt")}
            val expected=File(ctx.cacheDir,UUID.randomUUID().toString())
            val hash=try { expected.writeBytes(server.download); requireNotNull(SyncCore.fileHashHex(expected)) } finally {expected.delete()}
            val target=File(root,"a.bin")
            event(101,"download","a.bin",hash)
            await("download"){server.paths.contains("/v1/sync/tasks/101/complete")}
            assertArrayEquals(server.download,target.readBytes())
            event(102,"download","a.bin","0".repeat(64))
            await("hash mismatch"){server.paths.contains("/v1/sync/tasks/102/failed")}
            assertArrayEquals(server.download,target.readBytes())
            event(103,"delete","../outside")
            await("traversal"){server.paths.contains("/v1/sync/tasks/103/failed")}
            event(104,"mkdir","remote")
            await("mkdir"){File(root,"remote").isDirectory}
            call("stop")
            val count=server.paths.count { it=="/v1/file/upload/init" }
            await("restart"){it.optInt("cycles")>0 && !it.optBoolean("failed")}
            assertEquals(count,server.paths.count { it=="/v1/file/upload/init" })
            event(105,"delete","a.bin")
            await("remote delete"){server.paths.contains("/v1/sync/tasks/105/complete")}
            assertFalse(target.exists())
            assertFalse(server.deletes.contains("a.bin"))
            // 模拟并发编辑，在收到离线冲突决策前保留双方版本。
            target.writeText("local fork")
            call("event",JSONObject().put("event","conflict").put("folder_id",7).put("conflict_id",22)
                .put("relative_path","a.bin").put("server_hash",hash))
            val quarantined=File(root,".syncpending/22/content")
            await("quarantine"){quarantined.isFile && target.isFile && target.readBytes().contentEquals(server.download)}
            assertEquals("local fork",quarantined.readText())
            server.resolutionHash=hash
            call("stop")
            await("offline resolution"){ !quarantined.exists() && it.optInt("uploads")>0 }
            assertEquals("local fork",target.readText())
            assertEquals(hash, server.init.getString("base_hash"))
            await("conflict ack") { server.paths.contains("/v1/sync/conflicts/22/applied") }
            assertFalse(quarantined.parentFile!!.exists())
            // 网关 503 在上传执行器内部重试，业务拒绝则返回同步引擎。两者均不能提前提交基线。
            val accepted = call().getInt("uploads")
            val completed = server.paths.count { it == "/v1/file/upload/complete" }
            server.initCode = 503
            val late = File(root,"later.txt").apply { writeText("retry") }
            await("temporary retry") { server.lateAttempts.get() >= 2 }
            assertEquals(accepted, call().getInt("uploads"))
            assertEquals(completed, server.paths.count { it == "/v1/file/upload/complete" })
            server.initCode = 422
            await("business rejection") { it.optBoolean("failed") && server.rejected }
            assertEquals(accepted, call().getInt("uploads"))
            server.initCode = 200
            await("retry accepted") {
                !it.optBoolean("failed") && it.optInt("uploads") == accepted + 1 &&
                    server.init.optString("name") == late.name && server.chunk.decodeToString() == "retry"
            }
            val scans=server.paths.count {it=="/v1/sync/scan"}
            await("periodic scan",820){ server.paths.count {it=="/v1/sync/scan"}>scans }
            assertTrue(server.authOk)
        } finally {
            try { call("stop") } finally { client.close();server.close();root.deleteRecursively() }
        }
    }

    private class Fixture {
        private val socket=ServerSocket(0,20,InetAddress.getByName("127.0.0.1"))
        val port=socket.localPort
        val paths=CopyOnWriteArrayList<String>()
        val deletes=CopyOnWriteArrayList<String>()
        @Volatile var download="server bytes".encodeToByteArray()
        @Volatile var chunk=ByteArray(0)
        @Volatile var init=JSONObject()
        @Volatile var renewed=false
        @Volatile var authOk=true
        @Volatile var initCode = 200
        @Volatile var rejected = false
        val lateAttempts = java.util.concurrent.atomic.AtomicInteger()
        @Volatile var rejectReceipt=false
        @Volatile var resolutionHash=""
        init {
            thread(isDaemon=true) {
                while(!socket.isClosed){
                    val peer=runCatching { socket.accept() }.getOrNull() ?: return@thread
                    thread(isDaemon=true) { peer.use { runCatching { serve(it) } } }
                }
            }
        }
        fun close()=socket.close()
        private fun serve(peer:Socket) {
            peer.soTimeout=5000
            val input=peer.getInputStream().buffered()
            fun line():String=buildString {
                while(length<8192){
                    val byte=input.read()
                    if(byte<0 || byte==10) break
                    if(byte!=13)append(byte.toChar())
                }
            }
            val path=line().split(" ")[1].substringBefore('?')
            val headers=generateSequence {line().takeIf { it.isNotEmpty() }}.associate {
                it.substringBefore(':').lowercase() to it.substringAfter(':').trim()
            }
            if (path=="/v1/ws/connect") {
                check(headers["token"]=="test-only")
                check(JSONObject(headers.getValue("x-device-info")).getString("deviceName")=="安卓📱")
                val seed=headers.getValue("sec-websocket-key")+"258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
                val accept=android.util.Base64.encodeToString(java.security.MessageDigest.getInstance("SHA-1")
                    .digest(seed.encodeToByteArray()), android.util.Base64.NO_WRAP)
                paths.add(path)
                val frame="""{"type":"file_sync","content":{"event":"task_created","task_id":808,"task_type":"mkdir","folder_id":7,"relative_path":"from-socket"}}""".encodeToByteArray()
                peer.getOutputStream().apply {
                    write("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: $accept\r\n\r\n".encodeToByteArray())
                    write(0x81); write(126); write(frame.size shr 8); write(frame.size); write(frame); flush()
                }
                peer.soTimeout=25000
                input.read()
                return
            }
            if(headers["token"] !in setOf("test-only","renewed")||headers["device-id"]!="test-device")authOk=false
            if (headers["token"]=="renewed") renewed=true
            val body=ByteArray(headers["content-length"]?.toInt()?:0)
            java.io.DataInputStream(input).readFully(body)
            paths.add(path)
            val data:Any=when(path){
                "/v1/sync/folder"->JSONObject("""{"id":7,"user_id":1,"enabled":true,"remote_path":"cloud","direction":"bidirectional"}""")
                "/v1/sync/tasks/pending","/v1/sync/conflicts"->JSONArray()
                "/v1/sync/conflicts/22"->JSONObject("""{"id":22,"folder_id":7,"device_id":"test-device","relative_path":"a.bin","status":"resolved","resolution":"keep_local"}""").put("server_hash",resolutionHash)
                "/v1/file/upload/init"->{
                    init=JSONObject(body.decodeToString())
                    val size=init.getLong("total_size")
                    JSONObject("""{"upload_id":"fixture","streaming":true,"total_size":$size,"missing":[[0,$size]]}""")
                }
                "/v1/file/upload/chunk"->{chunk=body;JSONObject().put("length",body.size).put("received_bytes",body.size).put("complete",true)}
                "/v1/file/upload/complete"->JSONObject().put("file_name",init.getString("name")).put("file_size",chunk.size)
                    .put("storage_path","cloud").put("file_hash",init.getString("file_hash")).put("synced",true)
                "/v1/sync/notify"->{
                    val notice=JSONObject(body.decodeToString())
                    if(notice.optString("action")=="delete")deletes.add(notice.getString("relative_path"))
                    JSONObject()
                }
                else->JSONObject()
            }
            val code = when {
                rejectReceipt && path.endsWith("/applied") -> 503
                path == "/v1/file/upload/init" && init.optString("name") == "later.txt" -> {
                    val status = initCode
                    lateAttempts.incrementAndGet()
                    if (status == 422) rejected = true
                    status
                }
                else -> 200
            }
            val bytes=if(path=="/v1/file/download")download else
                JSONObject().put("code",code).put("message","ok").put("data",data).toString().encodeToByteArray()
            peer.getOutputStream().apply {
                write("HTTP/1.1 200 OK\r\nContent-Length: ${bytes.size}\r\nConnection: close\r\n\r\n".encodeToByteArray())
                write(bytes);flush()
            }
        }
    }
}
