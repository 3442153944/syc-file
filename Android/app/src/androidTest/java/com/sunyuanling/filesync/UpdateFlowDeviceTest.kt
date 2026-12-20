package com.sunyuanling.filesync

import androidx.activity.ComponentActivity
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.test.espresso.Espresso.pressBack
import androidx.test.platform.app.InstrumentationRegistry
import com.sunyuanling.filesync.api.update.AppReleaseDto
import com.sunyuanling.filesync.api.update.CheckResult
import com.sunyuanling.filesync.ui.components.update.UpdatePrompt
import com.sunyuanling.filesync.update.UpdateController
import com.sunyuanling.filesync.update.UpdateController.DownloadState
import com.sunyuanling.filesync.update.UpdateDownload
import com.sunyuanling.filesync.update.UpdatePolicy
import com.sunyuanling.filesync.util.Blake3Util
import okhttp3.OkHttpClient
import okhttp3.Request
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.BeforeClass
import org.junit.Rule
import org.junit.Test
import java.net.InetAddress
import java.net.ServerSocket
import java.nio.file.Files
import kotlin.concurrent.thread

/** 隔离包以合成发布记录和回环下载运行，不连接服务器、不启动安装器。 */
class UpdateFlowDeviceTest {
    companion object {
        @JvmStatic @BeforeClass fun isolated() {
            assumeTrue(InstrumentationRegistry.getInstrumentation().targetContext.packageName ==
                "com.sunyuanling.filesync.runtime.meshtest")
        }
    }

    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val release = AppReleaseDto(platform = "android", versionName = "2.0", versionCode = 20)

    @Test fun optionalThenRequired() {
        val policy = UpdatePolicy()
        val check = CheckResult(true, false, release)
        val current = mutableStateOf(policy.apply("fixture", 10, check, false))
        val state = mutableStateOf<DownloadState>(DownloadState.Idle)
        var installs = 0
        compose.setContent {
            current.value?.let { info ->
                UpdatePrompt(info, state.value, dismiss = {
                    if (policy.dismiss(false)) current.value = null
                }, install = {
                    installs++
                    state.value = DownloadState.Downloading(.5f)
                })
            }
        }
        compose.onNodeWithText("发现新版本").assertExists()
        compose.onNodeWithText("稍后").performClick()
        compose.onNodeWithText("发现新版本").assertDoesNotExist()
        compose.runOnIdle {
            assertNull(policy.apply("fixture", 10, check, false))
            current.value = policy.apply("fixture", 10, check.copy(mandatory = true), false)
        }
        compose.onNodeWithText("发现重要更新").assertExists()
        compose.onNodeWithText("稍后").assertDoesNotExist()
        pressBack()
        compose.onNodeWithText("发现重要更新").assertExists()
        compose.onNodeWithText("下载并安装").performClick()
        compose.onNodeWithText("下载并安装").assertIsNotEnabled()
        compose.onNodeWithText("下载中 50%").assertExists()
        compose.runOnIdle { state.value = DownloadState.Error("模拟错误") }
        compose.onNodeWithText("重试").performClick()
        compose.runOnIdle {
            assertEquals(2, installs)
            state.value = DownloadState.ReadyToInstall
        }
        compose.onNodeWithText("继续安装").assertExists()
        compose.runOnIdle { current.value = policy.apply("fixture", 10, CheckResult(false), false) }
        compose.onNodeWithText("发现重要更新").assertDoesNotExist()
    }

    @Test fun loopbackDownloadAndInvalidArchive() {
        val ctx = compose.activity
        val dir = Files.createTempDirectory(ctx.cacheDir.toPath(), "mock-update").toFile()
        val body = "非安装包，仅用于测试".toByteArray()
        val dto = release.copy(fileSize = body.size.toLong(), fileHash = Blake3Util.toHex(Blake3Util.hash(body)))
        val loader = UpdateDownload(OkHttpClient.Builder().proxy(java.net.Proxy.NO_PROXY).build(), dir)
        try {
            ServerSocket(0, 1, InetAddress.getByName("127.0.0.1")).use { server ->
                thread(isDaemon = true) {
                    repeat(3) { index ->
                        val socket = runCatching { server.accept() }.getOrNull() ?: return@thread
                        socket.use {
                            val input = it.getInputStream().bufferedReader()
                            while (!input.readLine().isNullOrEmpty()) { /* 读完请求头 */ }
                            val type = if (index == 0) "application/json" else "application/octet-stream"
                            it.getOutputStream().apply {
                                write("HTTP/1.1 200 OK\r\nContent-Type: $type\r\nContent-Length: ${body.size}\r\nConnection: close\r\n\r\n".toByteArray())
                                write(body)
                            }
                        }
                    }
                }
                val req = Request.Builder().url("http://127.0.0.1:${server.localPort}/file").build()
                assertTrue(runCatching { loader.fetch(dto, req) }.isFailure)
                assertTrue(runCatching { loader.fetch(dto.copy(fileHash = "a".repeat(64)), req) }.isFailure)
                assertTrue(dir.listFiles()!!.isEmpty())
                val file = loader.fetch(dto, req)
                assertArrayEquals(body, file.readBytes())
                assertTrue(runCatching { UpdateController.verifyArchive(ctx, file, 20) }.isFailure)
            }
        } finally {
            dir.listFiles()?.forEach { it.delete() }
            dir.delete()
        }
    }
}
