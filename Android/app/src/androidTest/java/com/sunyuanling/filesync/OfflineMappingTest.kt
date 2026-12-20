package com.sunyuanling.filesync

import androidx.activity.ComponentActivity
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.isToggleable
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.BeforeClass
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import androidx.navigation.compose.rememberNavController
import com.sunyuanling.filesync.sync.SyncMapping
import com.sunyuanling.filesync.sync.SyncMappingStore
import com.sunyuanling.filesync.ui.components.serverSetting.ConfigManager
import com.sunyuanling.filesync.ui.screen.files.SyncFolderMapScreen
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test

/** 仅在隔离测试包中验证离线编辑，不修改常用应用的服务器或映射。 */
class OfflineMappingTest {
    companion object {
        /** 在创建规则和启动空 Activity 之前排除普通安装包。 */
        @JvmStatic
        @BeforeClass
        fun requireIsolatedBuild() {
            val app = InstrumentationRegistry.getInstrumentation().targetContext
            assumeTrue(app.packageName == "com.sunyuanling.filesync.runtime.meshtest")
        }
    }

    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    @Test
    fun editWithoutServer() {
        val activity = compose.activity
        val before = activity.filesDir.resolve("offline-before").absolutePath
        val after = activity.filesDir.resolve("offline-after").absolutePath
        AppConfig.server = "127.0.0.1"
        AppConfig.port = 1
        AppConfig.isHttps = false
        AppConfig.forceKeepAliveEnabled = false
        AppConfig.autoSyncIntervalMs = 123000L
        ConfigManager.save()
        AppConfig.port = 2
        AppConfig.isHttps = true
        AppConfig.autoSyncIntervalMs = 0
        ConfigManager.load()
        check(AppConfig.port == 1 && !AppConfig.isHttps && AppConfig.autoSyncIntervalMs == 123000L)
        SyncMappingStore.put(SyncMapping(7L, before, enabled = false))
        compose.setContent { SyncFolderMapScreen(rememberNavController()) }
        compose.onNodeWithText("本机映射 #7").assertExists()
        compose.onNodeWithText("设置").performScrollTo().performClick()
        compose.onNode(hasSetTextAction()).performTextReplacement(after)
        compose.onNodeWithText("保存").performClick()
        compose.onNodeWithText(after).assertExists()
        SyncMappingStore.load()
        check(SyncMappingStore.mappings.value[7L] == SyncMapping(7L, after, false))
        compose.onNode(isToggleable()).performScrollTo().performClick()
        compose.waitForIdle()
        SyncMappingStore.load()
        check(SyncMappingStore.mappings.value[7L] == SyncMapping(7L, after, true))
        compose.onNodeWithText("解除").performScrollTo().performClick()
        compose.onNodeWithText("解除映射").performClick()
        compose.waitForIdle()
        SyncMappingStore.load()
        check(7L !in SyncMappingStore.mappings.value)
    }
}
