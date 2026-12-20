package com.sunyuanling.filesync.update

import com.sunyuanling.filesync.api.update.AppReleaseDto
import com.sunyuanling.filesync.api.update.CheckResult
import com.sunyuanling.filesync.util.Blake3Util
import okhttp3.OkHttpClient
import okhttp3.Request
import org.junit.Assert.*
import org.junit.Test
import java.net.ServerSocket
import java.net.InetAddress
import java.nio.file.Files
import kotlin.concurrent.thread

class UpdatePolicyTest {
    private val release = AppReleaseDto(platform = "android", versionCode = 12)
    private val optional = CheckResult(true, false, release)

    @Test fun dismissOnlyAffectsSameAutomaticOffer() {
        val policy = UpdatePolicy()
        assertNotNull(policy.apply("server", 10, optional, false))
        assertFalse(policy.dismiss(true))
        assertTrue(policy.dismiss(false))
        assertNull(policy.apply("server", 10, optional, false))
        assertNotNull(policy.apply("other", 10, optional, false))
        assertNotNull(policy.apply("server", 10, optional, true))
    }

    @Test fun mandatoryPromotionAndWithdrawal() {
        for (required in listOf(optional.copy(mandatory = true),
            optional.copy(release = release.copy(mandatory = true)),
            optional.copy(release = release.copy(minVersionCode = 11)))) {
            val policy = UpdatePolicy()
            policy.apply("server", 10, optional, false)
            assertTrue(policy.dismiss(false))
            assertTrue(policy.apply("server", 10, required, false)!!.mandatory)
            assertFalse(policy.dismiss(false))
            assertTrue(runCatching { policy.apply("server", 10, CheckResult(true), false) }.isFailure)
            assertTrue(policy.offer!!.mandatory)
            assertNull(policy.apply("server", 10, CheckResult(false), false))
        }
    }

    @Test fun ignoreStaleAndWrongPlatform() {
        val policy = UpdatePolicy()
        assertNull(policy.apply("s", 12, optional, true))
        assertNull(policy.apply("s", 13, optional, true))
        assertNull(policy.apply("s", 10, optional.copy(release = release.copy(platform = "windows")), true))
        assertNull(policy.apply("s", 10, optional.copy(release = release.copy(enabled = false)), true))
        assertFalse(policy.apply("s", 10, optional.copy(release = release.copy(minVersionCode = 10)), true)!!.mandatory)
    }

    @Test fun strictArchiveIdentity() {
        val installed = ApkIdentity("test", 11, setOf("a"))
        val valid = installed.copy(code = 12)
        valid.checkUpgrade(installed, 12)
        for (apk in listOf(installed, installed.copy(code = 10), valid.copy(code = 13),
            valid.copy(name = "other"), valid.copy(signers = setOf("b")), valid.copy(signers = emptySet()))) {
            assertTrue(runCatching { apk.checkUpgrade(installed, 12) }.isFailure)
        }
    }

    @Test fun downloadChecksHttpSizeHashAndCache() {
        val bytes = ByteArray(90001) { it.toByte() }
        val meta = release.copy(fileSize = bytes.size.toLong(), fileHash = Blake3Util.toHex(Blake3Util.hash(bytes)))
        val dir = Files.createTempDirectory("update-test-").toFile()
        val client = OkHttpClient.Builder().proxy(java.net.Proxy.NO_PROXY).build()
        val downloader = UpdateDownload(client, dir)
        fun fetch(body: ByteArray, dto: AppReleaseDto = meta, type: String = "application/octet-stream",
                  status: Int = 200): java.io.File {
            ServerSocket(0, 1, InetAddress.getByName("127.0.0.1")).use { server ->
                val worker = thread(isDaemon = true) {
                    val peer = runCatching { server.accept() }.getOrNull() ?: return@thread
                    peer.use {
                        val reader = it.getInputStream().bufferedReader()
                        while (!reader.readLine().isNullOrEmpty()) { /* 读完请求头 */ }
                        it.getOutputStream().apply {
                            write("HTTP/1.1 $status Status\r\nContent-Type: $type\r\nContent-Length: ${body.size}\r\nConnection: close\r\n\r\n".toByteArray())
                            write(body)
                        }
                    }
                }
                try {
                    val req = Request.Builder().url("http://127.0.0.1:${server.localPort}/fixture").build()
                    return downloader.fetch(dto, req)
                } finally {
                    server.close()
                    worker.join(3000)
                }
            }
        }
        try {
            assertTrue(runCatching { fetch(bytes, meta.copy(fileHash = "")) }.isFailure)
            assertTrue(runCatching { fetch(bytes, status = 206) }.isFailure)
            assertTrue(runCatching { fetch("{}".toByteArray(), type = "application/json") }.isFailure)
            assertTrue(runCatching { fetch(bytes.copyOf(1)) }.isFailure)
            assertTrue(runCatching { fetch(bytes, meta.copy(fileHash = "f".repeat(64))) }.isFailure)
            assertTrue(dir.listFiles()!!.isEmpty())
            val apk = fetch(bytes)
            assertArrayEquals(bytes, apk.readBytes())
            apk.writeBytes(ByteArray(bytes.size))
            assertArrayEquals(bytes, fetch(bytes).readBytes())
            assertArrayEquals(bytes, fetch("".toByteArray(), status = 500).readBytes())
        } finally {
            dir.listFiles()?.forEach { it.delete() }
            dir.delete()
        }
    }
}
