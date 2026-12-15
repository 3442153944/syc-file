package com.sunyuanling.filesync.service

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import com.sunyuanling.filesync.AppConfig
import com.sunyuanling.filesync.network.Request
import com.sunyuanling.filesync.sync.SyncEngine
import kotlinx.coroutines.*

/** 常驻服务不可用时由系统安排有网络的一轮补同步，进程回收和重启后仍有效。 */
class SyncRecoveryJob : JobService() {
    companion object {
        const val ID = 9132
        fun schedule(context: Context): Boolean {
            val scheduler = context.getSystemService(JobScheduler::class.java)
            if (RootKeepAlive.paused.value || !AppConfig.autoSyncEnabled || !AppConfig.forceKeepAliveEnabled) {
                scheduler.cancel(ID)
                return false
            }
            val interval = AppConfig.autoSyncIntervalMs.coerceIn(900_000L, 3_600_000L)
            if (scheduler.getPendingJob(ID)?.intervalMillis == interval) return true
            val job = JobInfo.Builder(ID, ComponentName(context, SyncRecoveryJob::class.java))
                .setPersisted(true)
                .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                .setPeriodic(interval)
                .build()
            return scheduler.schedule(job) == JobScheduler.RESULT_SUCCESS
        }
        fun cancel(context: Context) = context.getSystemService(JobScheduler::class.java).cancel(ID)
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var work: Job? = null
    override fun onStartJob(params: JobParameters): Boolean {
        if (RootKeepAlive.paused.value || SyncKeepAliveService.running.value || !AppConfig.autoSyncEnabled || !AppConfig.forceKeepAliveEnabled) return false
        work = scope.launch {
            try {
                withContext(Dispatchers.IO) {
                    if (Request.hasToken() && !RootKeepAlive.paused.value) SyncEngine.scheduledCatchUp(applicationContext)
                }
                jobFinished(params, false)
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                jobFinished(params, true)
            }
        }
        return true
    }

    override fun onStopJob(params: JobParameters): Boolean {
        work?.cancel()
        return !RootKeepAlive.paused.value && AppConfig.autoSyncEnabled && AppConfig.forceKeepAliveEnabled
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }
}
