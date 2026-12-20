package com.example.filesync

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import android.app.NotificationManager
import com.sunyuanling.filesync.AppConfig
import com.sunyuanling.filesync.service.SyncPowerPolicy
import com.sunyuanling.filesync.core.DevicePairing
import com.sunyuanling.filesync.network.Request
import com.sunyuanling.filesync.service.SyncKeepAliveService
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** 仅允许同时启用 -PpairTest=true 和 -PmeshTest=true 的隔离构建连接本地测试服务。 */
@RunWith(AndroidJUnit4::class)
class PairingDeviceTest {
    @Test fun pairingAndForegroundService() = runBlocking {
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        check(ctx.packageName.endsWith(".pair.meshtest"))
        val status = ctx.contentResolver.call(DevicePairing.uri(ctx), "status", null, null)
        val pid = requireNotNull(status).getInt("pid")
        assertTrue(pid > 0 && pid != android.os.Process.myPid())
        val base = "http://127.0.0.1:18991"
        val requireStored = InstrumentationRegistry.getArguments().getString("requireStored") == "true"
        val first = DevicePairing.exchange(ctx, base, "pair_test", "emulator-5557-test", !requireStored)
        if (requireStored) check(first is DevicePairing.Result.SignedIn)
        if (first is DevicePairing.Result.Pending) {
            assertEquals(12, first.code.length)
            delay(1500)
        }
        val next = DevicePairing.exchange(ctx, base, "pair_test", "emulator-5557-test", false, (first as? DevicePairing.Result.Pending)?.code)
        check(next is DevicePairing.Result.SignedIn)
        assertEquals("pair_test", next.data.user.username)
        val url = java.net.URL("$base/v1/user/verify")
        val verify = url.openConnection() as java.net.HttpURLConnection
        try {
            verify.requestMethod = "POST"
            verify.setRequestProperty("Device-Id", "emulator-5557-test")
            verify.setRequestProperty("Token", next.data.token)
            assertEquals(200, verify.responseCode)
        } finally { verify.disconnect() }
        // 测试不使用真实用户文件、凭证或映射。
        AppConfig.autoSyncEnabled = false
        AppConfig.forceKeepAliveEnabled = true
        Request.savePairedSession(base, "pair_test", next.data.token)
        val exempt = SyncPowerPolicy.exempt(ctx)
        try {
            assertEquals(exempt, SyncPowerPolicy.exempt(ctx))
            DevicePairing.clear()
            assertTrue(Request.hasToken())
            SyncKeepAliveService.resume(ctx)
            withTimeout(8000) { while (!SyncKeepAliveService.running.value) delay(100) }
            delay(35_000)
            assertTrue(SyncKeepAliveService.running.value)
            val notifications = ctx.getSystemService(NotificationManager::class.java)
            assertTrue(notifications.activeNotifications.any {
                it.id == SyncKeepAliveService.FG_NOTIF_ID && it.notification.contentIntent != null
            })
        } finally {
            SyncKeepAliveService.stop(ctx)
            Request.clearToken()
            assertEquals(exempt, SyncPowerPolicy.exempt(ctx))
        }
    }
}
