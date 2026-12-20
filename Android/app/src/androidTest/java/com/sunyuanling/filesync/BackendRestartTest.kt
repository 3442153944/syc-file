package com.sunyuanling.filesync

import androidx.test.platform.app.InstrumentationRegistry
import com.sunyuanling.filesync.core.BackendState
import com.sunyuanling.filesync.core.DevicePairing
import com.sunyuanling.filesync.sync.SyncEngine
import com.sunyuanling.filesync.sync.SyncMapping
import com.sunyuanling.filesync.sync.SyncMappingStore
import com.sunyuanling.filesync.service.RootKeepAlive
import com.sunyuanling.filesync.ui.components.serverSetting.ConfigManager
import org.json.JSONObject
import org.junit.Test
import org.junit.Assume.assumeTrue
import java.io.File

/** 需显式启用，HTTP 和 WebSocket 测试服务必须在目标进程退出后继续运行。 */
class BackendRestartTest {
    @Test fun prepare() {
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        assumeTrue(ctx.packageName == "com.sunyuanling.filesync.runtime.meshtest")
        val root = File(ctx.filesDir,"runtime-probe").apply { mkdirs() }
        AppConfig.server="127.0.0.1"
        AppConfig.port=18973
        AppConfig.routePath=""
        AppConfig.isHttps=false
        AppConfig.forceKeepAliveEnabled=true
        AppConfig.autoSyncEnabled=true
        AppConfig.autoSyncIntervalMs=60000L
        AppConfig.syncOnWifiOnly=false
        ConfigManager.save()
        RootKeepAlive.setSession(ctx,true,false)
        SyncMappingStore.put(SyncMapping(7,root.absolutePath))
        val base=AppConfig.getConfiguredBaseUrl()
        val cfg=JSONObject().put("server_id",base).put("base",base).put("interval",60000)
            .put("device","runtime-probe").put("token","loopback-only").put("ws_info",JSONObject())
        val result=BackendState.call("install",JSONObject().put("config",cfg).put("wifi_only",false))
        check(result.getBoolean("ready"))
        check(BackendState.call("settings").getJSONArray("mappings").length()==1)
    }
}
