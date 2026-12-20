package com.sunyuanling.filesync

import androidx.test.platform.app.InstrumentationRegistry
import com.sunyuanling.filesync.network.Request
import com.sunyuanling.filesync.update.UpdateController
import com.sunyuanling.filesync.update.UpdateController.DownloadState
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.io.File

/** 仅运行在隔离包。宿主通过 adb reverse 提供已签名的下一版本，安装由外部测试脚本确认。 */
class UpgradeCandidateTest {
    @Test fun downloadSignedUpgrade() = runBlocking {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val args = InstrumentationRegistry.getArguments()
        val next = args.getString("candidate")?.toLongOrNull()
        assumeTrue(context.packageName == "com.sunyuanling.filesync.runtime.meshtest" && next != null)
        val required = args.getString("required") == "true"
        AppConfig.server = "127.0.0.1"
        AppConfig.port = 19439
        AppConfig.routePath = ""
        AppConfig.isHttps = false
        check(AppConfig.getBaseUrl().trimEnd('/') == "http://127.0.0.1:19439")
        Request.saveToken("loopback-update-fixture")
        assertTrue(UpdateController.checkNow(context, manual = false).getOrThrow())
        val offer = requireNotNull(UpdateController.available.value)
        assertEquals(requireNotNull(next), offer.release.versionCode)
        assertEquals(required, offer.mandatory)
        UpdateController.dismiss()
        if (required) {
            assertEquals(offer, UpdateController.available.value)
        } else {
            assertNull(UpdateController.available.value)
            assertTrue(UpdateController.checkNow(context, manual = true).getOrThrow())
        }
        UpdateController.downloadAndInstall(context)
        val result = withTimeout(120000L) {
            UpdateController.downloadState.first { it is DownloadState.ReadyToInstall || it is DownloadState.Error }
        }
        assertEquals(DownloadState.ReadyToInstall, result)
        val apk = File(context.cacheDir, "update/app_" + next + ".apk")
        UpdateController.verifyArchive(context, apk, requireNotNull(next))
        assertEquals(offer.release.fileSize, apk.length())
    }
}
