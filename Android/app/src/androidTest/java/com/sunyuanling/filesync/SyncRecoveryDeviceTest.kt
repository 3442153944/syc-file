package com.sunyuanling.filesync

import android.app.job.JobScheduler
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.sunyuanling.filesync.service.SyncRecoveryJob
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class SyncRecoveryDeviceTest {
    @Test fun persistedRecoveryRequiresBothSwitches() {
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        assumeTrue(ctx.packageName.endsWith(".meshtest"))
        val scheduler = ctx.getSystemService(JobScheduler::class.java)
        val oldKeep = AppConfig.forceKeepAliveEnabled
        val oldAuto = AppConfig.autoSyncEnabled
        val oldInterval = AppConfig.autoSyncIntervalMs
        try {
            AppConfig.autoSyncEnabled = true
            AppConfig.forceKeepAliveEnabled = false
            assertFalse(SyncRecoveryJob.schedule(ctx))
            AppConfig.forceKeepAliveEnabled = true
            AppConfig.autoSyncIntervalMs = 60_000L
            assertTrue(SyncRecoveryJob.schedule(ctx))
            val job = checkNotNull(scheduler.getPendingJob(SyncRecoveryJob.ID))
            assertTrue(job.isPeriodic && job.isPersisted)
            assertEquals(900_000L, job.intervalMillis)
            AppConfig.autoSyncIntervalMs = 1_800_000L
            assertTrue(SyncRecoveryJob.schedule(ctx))
            assertEquals(1_800_000L, scheduler.getPendingJob(SyncRecoveryJob.ID)?.intervalMillis)
            AppConfig.autoSyncEnabled = false
            assertFalse(SyncRecoveryJob.schedule(ctx))
            assertNull(scheduler.getPendingJob(SyncRecoveryJob.ID))
        } finally {
            AppConfig.forceKeepAliveEnabled = oldKeep
            AppConfig.autoSyncEnabled = oldAuto
            AppConfig.autoSyncIntervalMs = oldInterval
            SyncRecoveryJob.cancel(ctx)
        }
    }
}
