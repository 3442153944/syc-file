package com.sunyuanling.filesync.service

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import com.sunyuanling.filesync.core.BackendState
import org.json.JSONObject
import com.sunyuanling.filesync.core.ClientCoreProvider
import kotlinx.coroutines.*

/** 常驻服务不可用时由系统安排有网络的一轮补同步，进程回收和重启后仍有效。 */
class SyncRecoveryJob : JobService() {
    companion object {
        const val ID = 9132
        fun schedule(context: Context): Boolean = schedule(context,BackendState.call("plan"))

/** 按 Rust 返回的计划更新系统调度，手动暂停期间不得由定时任务解除暂停。 */
        fun schedule(context: Context, plan: JSONObject): Boolean {
            val scheduler = context.getSystemService(JobScheduler::class.java)
            if (!plan.optBoolean("scheduled")) {
                scheduler.cancel(ID)
                return false
            }
            // JobScheduler 的定期任务最短十五分钟。Rust 自身仍按用户设定的周期扫描。
            val interval = plan.getLong("job_ms").coerceAtLeast(15 * 60_000L)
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
        if (ClientCoreProvider.foreground) return false
        work = scope.launch {
            val retry = try {
                withContext(Dispatchers.IO) {
                    val ctx = applicationContext
                    try {
                        withTimeout(480000L) {
                            var state = ClientCoreProvider.checkNetwork(ctx, scan = true)
                            val start = state.optLong("cycles")
                            while (state.optBoolean("ready") && !state.optBoolean("waiting") && !ClientCoreProvider.foreground &&
                                !state.has("error") && (state.optLong("cycles") == start || state.optBoolean("busy"))) {
                                delay(1000)
                                state = ClientCoreProvider.checkNetwork(ctx)
                            }
                            state.optBoolean("failed") || state.has("error")
                        }
                    } finally { ClientCoreProvider.suspendWorker(ctx) }
                }
            } catch (_: TimeoutCancellationException) { true }
            catch (e: CancellationException) { throw e }
            catch (_: Exception) { true }
            jobFinished(params,retry)
        }
        return true
    }

    override fun onStopJob(params: JobParameters): Boolean {
        work?.cancel()
        return true
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }
}
