package com.sunyuanling.filesync

import androidx.test.platform.app.InstrumentationRegistry
import com.sunyuanling.filesync.service.*
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.util.zip.ZipInputStream

class RootKeepAliveDeviceTest {
    @Test fun pauseSurvivesReentryAndBlocksScheduledWork() {
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        assumeTrue(ctx.packageName.endsWith(".meshtest"))
        val oldKeep = AppConfig.forceKeepAliveEnabled
        val oldAuto = AppConfig.autoSyncEnabled
        val paused = RootKeepAlive.paused.value
        val active = RootKeepAlive.sessionActive(ctx)
        try {
            AppConfig.forceKeepAliveEnabled = true
            AppConfig.autoSyncEnabled = true
            SyncKeepAliveService.stop(ctx, manual = true)
            RootKeepAlive.init(ctx)
            SyncKeepAliveService.start(ctx)
            assertTrue(RootKeepAlive.paused.value)
            assertFalse(RootKeepAlive.sessionActive(ctx))
            assertFalse(SyncRecoveryJob.schedule(ctx))
            RootKeepAlive.setSession(ctx, true, paused = false)
            assertTrue(RootKeepAlive.sessionActive(ctx))
            assertTrue(SyncRecoveryJob.schedule(ctx))
        } finally {
            AppConfig.forceKeepAliveEnabled = oldKeep
            AppConfig.autoSyncEnabled = oldAuto
            RootKeepAlive.setSession(ctx, active, paused)
            SyncRecoveryJob.cancel(ctx)
        }
    }

    @Test fun packagedSettingsAreManualOnly() {
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        ZipInputStream(ctx.assets.open("FileSync-Settings.zip")).use { zip ->
            val names = generateSequence { zip.nextEntry?.name }.toList()
            assertEquals(listOf("action.sh", "module.prop"), names.sorted())
        }
    }
}
