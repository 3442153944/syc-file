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
        // 主界面、系统分享和独立预览等入口统一计数，Activity 交接时仍视为应用内。
        registerActivityLifecycleCallbacks(object : ActivityLifecycleCallbacks {
            private var started = 0

            override fun onActivityStarted(activity: Activity) {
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
        if (packageName.endsWith(".meshtest")) ConfigManager.useIsolatedTestStorage()
        runCatching { ConfigManager.init() }
        com.sunyuanling.filesync.service.RootKeepAlive.init(this)
        Request.init(this)
        com.sunyuanling.filesync.core.SyncPlanner.init(this)
        QuickShareController.init(this)
    }
}
