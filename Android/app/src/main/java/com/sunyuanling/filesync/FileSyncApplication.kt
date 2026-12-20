package com.sunyuanling.filesync

import android.app.Application
import android.app.Activity
import android.os.Bundle
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import com.sunyuanling.filesync.network.Request
import com.sunyuanling.filesync.share.QuickShareController
import com.sunyuanling.filesync.ui.components.serverSetting.ConfigManager

class FileSyncApplication : Application() {
    private val visible = MutableStateFlow(false)
    val hasVisibleActivity = visible.asStateFlow()

    override fun onCreate() {
        super.onCreate()
        val process = if (android.os.Build.VERSION.SDK_INT >= 28) Application.getProcessName()
        else getSystemService(android.app.ActivityManager::class.java).runningAppProcesses
            ?.firstOrNull { it.pid == android.os.Process.myPid() }?.processName
        if (process == "$packageName:client_core") return
        // 主界面、系统分享和独立预览等入口统一计数，Activity 交接时仍视为应用内。
        registerActivityLifecycleCallbacks(object : ActivityLifecycleCallbacks {
            private var started = 0

            override fun onActivityStarted(activity: Activity) {
                if (started == 0) com.sunyuanling.filesync.core.TransferBackend.restore()
                started++
                visible.value = true
            }

            override fun onActivityStopped(activity: Activity) {
                started--
                visible.value = started > 0
            }

            override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) = Unit
            override fun onActivityResumed(activity: Activity) = Unit
            override fun onActivityPaused(activity: Activity) = Unit
            override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) = Unit
            override fun onActivityDestroyed(activity: Activity) = Unit
        })
        com.sunyuanling.filesync.core.BackendState.init(this)
        if (packageName.endsWith(".pair.meshtest")) {
            AppConfig.server = "127.0.0.1"
            AppConfig.port = 18991
            AppConfig.isHttps = false
            AppConfig.autoSyncEnabled = false
        } else {
            if (packageName.endsWith(".runtime.meshtest")) {
                AppConfig.server="127.0.0.1"
                AppConfig.port=18973
                AppConfig.isHttps=false
            }
            ConfigManager.init()
        }
        com.sunyuanling.filesync.service.RootKeepAlive.init(this)
        Request.init(this)
        com.sunyuanling.filesync.core.TransferBackend.init(this)
        QuickShareController.init(this)
    }
}
