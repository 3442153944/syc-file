package com.sunyuanling.filesync

import com.sunyuanling.filesync.util.TransferPathStore
import android.Manifest
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.Settings
import android.util.Log
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.annotation.RequiresApi
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.foundation.selection.selectable
import androidx.compose.ui.semantics.Role
import com.sunyuanling.filesync.ui.theme.MobileLayout
import com.sunyuanling.filesync.dataClass.DownloadStatus
import com.sunyuanling.filesync.router.TransferDestination
import com.sunyuanling.filesync.router.PreviewDestination
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.navigation.NavDestination.Companion.hasRoute
import androidx.navigation.NavDestination.Companion.hierarchy
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.NavGraph.Companion.findStartDestination
import com.example.filesync.data.sync.WebSocketManager
import com.sunyuanling.filesync.network.AuthManager
import com.sunyuanling.filesync.network.Request
import com.sunyuanling.filesync.ui.components.serverSetting.ConfigManager
import com.sunyuanling.filesync.ui.theme.AppAppearance
import com.sunyuanling.filesync.ui.viewModel.data.DownloadController
import com.sunyuanling.filesync.util.FileLogger
import com.sunyuanling.filesync.util.FileLoggerConfig
import com.sunyuanling.filesync.util.PermissionHelper
import com.sunyuanling.filesync.router.AppNavHost
import com.sunyuanling.filesync.router.HomeDestination
import com.sunyuanling.filesync.router.LoginDestination
import com.sunyuanling.filesync.router.PermissionDestination
import com.sunyuanling.filesync.router.TopLevelDestination
import com.sunyuanling.filesync.ui.components.update.UpdateDialog
import com.sunyuanling.filesync.service.SyncKeepAliveService
import com.sunyuanling.filesync.sync.SyncEngine
import com.sunyuanling.filesync.update.UpdateController
import kotlinx.coroutines.launch
import java.io.File

class MainActivity : ComponentActivity() {
    companion object {
        const val OPEN_TRANSFERS = "com.sunyuanling.filesync.OPEN_TRANSFERS"
        const val OPEN_SYNC_SETTINGS = "com.sunyuanling.filesync.OPEN_SYNC_SETTINGS"
    }
    internal var requestedPage by mutableStateOf<String?>(null)
    private fun notificationPage(intent: Intent) =
        intent.action?.takeIf { it == OPEN_TRANSFERS || it == OPEN_SYNC_SETTINGS }

    override fun onStart() {
        super.onStart()
        if (AppConfig.forceKeepAliveEnabled) {
            // 通知栏暂停持续到主界面再次可见。
            // 应用初始化、广播接收器和定时任务都不能触发这次恢复。
            val plan = com.sunyuanling.filesync.core.BackendState.call("ui_open")
            com.sunyuanling.filesync.service.RootKeepAlive.refresh()
            if (plan.optBoolean("active")) SyncKeepAliveService.start(this)
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        requestedPage = notificationPage(intent)
    }

    @RequiresApi(Build.VERSION_CODES.VANILLA_ICE_CREAM)
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null) requestedPage = notificationPage(intent)
        try {
            ConfigManager.init()
        }
        catch(e: Exception){
            Log.w("ConfigManager", "配置文件读取失败: ${e.message}")
            Toast.makeText(this, "配置文件读取失败", Toast.LENGTH_SHORT).show()
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1001)
        }

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            if (!Environment.isExternalStorageManager()) {
                val intent = Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION)
                startActivity(intent)
            }
        }
        Request.init(this)
        TransferPathStore.init(this)
        // 关于页/设置页展示的版本号：从 PackageManager 读真实值，别再停在 AppConfig 里的默认 1.0.0
        runCatching {
            packageManager.getPackageInfo(packageName, 0).versionName
        }.getOrNull()?.takeIf { it.isNotBlank() }?.let { AppConfig.versionName = it }


        // 下载控制单例接入 Application Context（WS 观察与通知初始化）
        DownloadController.attach(this)

        enableEdgeToEdge()
        setContent {
            AppAppearance {
                AppInitializer()
            }
        }
    }
}

@RequiresApi(Build.VERSION_CODES.VANILLA_ICE_CREAM)
@Composable
fun AppInitializer() {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()

    var isChecking by remember { mutableStateOf(true) }
    var startDestination by remember { mutableStateOf<Any?>(null) }

    try {
        val logDir = File(Environment.getExternalStorageDirectory(), "FileSync/log")
        FileLogger.init(FileLoggerConfig(logDir = logDir))
    } catch (e: Exception) {
        Log.w("FileLogger", "日志初始化失败，等待权限: ${e.message}")
    }

    LaunchedEffect(Unit) {
        scope.launch {
            val hasBasicPermissions = PermissionHelper.hasAllPermissions(context)
            val hasManageStorage = PermissionHelper.hasManageExternalStoragePermission()
            startDestination = when {
                !(hasBasicPermissions && hasManageStorage) -> PermissionDestination
                !Request.hasToken() -> LoginDestination
                else -> HomeDestination
            }

            isChecking = false
        }
    }

    when {
        isChecking -> LoadingScreen()
        startDestination != null -> FileSyncApp(startDestination = startDestination!!)
    }
}

@Composable
private fun LoadingScreen() {
    Box(
        modifier = Modifier.fillMaxSize(),
        contentAlignment = Alignment.Center
    ) {
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(16.dp)
        ) {
            CircularProgressIndicator()
            Text("正在初始化...", fontSize = 16.sp)
        }
    }
}

@RequiresApi(Build.VERSION_CODES.VANILLA_ICE_CREAM)
@Composable
fun FileSyncApp(startDestination: Any) {
    val navController = rememberNavController()
    val lifecycleOwner = LocalLifecycleOwner.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()

    val navBackStackEntry by navController.currentBackStackEntryAsState()
    val currentDestination = navBackStackEntry?.destination

    // ========== 全局路由守卫：监听 401 事件 ==========
    LaunchedEffect(Unit) {
        AuthManager.authEvents.collect { event ->
            when (event) {
                is AuthManager.AuthEvent.TokenExpired -> {
                    Toast.makeText(context, "登录已过期，请重新登录", Toast.LENGTH_SHORT).show()
                    WebSocketManager.disconnect()
                    navController.navigate(LoginDestination) {
                        popUpTo(0) { inclusive = true }
                    }
                }
            }
        }
    }

    // 通过实际握手判断是否已授权和接管。只在主界面为已登录用户启用后台运行，
    // 不改自动同步开关，通知栏暂停期间也不通过普通轮询解除暂停。
    val transferPid by com.sunyuanling.filesync.core.TransferBackend.independentPid.collectAsState()
    val syncPid by SyncEngine.daemonPid.collectAsState()
    val independentPid = transferPid.takeIf { it > 0 } ?: syncPid
    LaunchedEffect(independentPid, currentDestination) {
        if (independentPid > 0 && !AppConfig.forceKeepAliveEnabled && Request.hasToken()) {
            ConfigManager.enableBackground()
            SyncKeepAliveService.start(context)
            if (AppConfig.autoSyncEnabled) {
                SyncEngine.start(context)
                SyncEngine.triggerCatchUp()
            }
        }
    }

    // ========== WebSocket 生命周期管理 ==========
    // 强制保活开启时连接归 SyncKeepAliveService 管：ON_STOP 不断开，退后台仍在线
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_START -> scope.launch {
                    if (Request.hasToken()) {
                        SyncKeepAliveService.start(context)
                        if (AppConfig.autoSyncEnabled) SyncEngine.start(context)
                        if (!WebSocketManager.isConnected()) WebSocketManager.connect(context)
                    }
                }
                Lifecycle.Event.ON_STOP -> {
                    if (!com.sunyuanling.filesync.service.RootKeepAlive.sessionActive(context)) {
                        WebSocketManager.disconnect()
                        SyncEngine.stop()
                    }
                }
                else -> {}
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    // ========== 登录后补连 WS ==========
    // Activity 的 ON_START 只在前后台切换时触发：更新后重装、或久未启动导致 token 失效
    // 重新登录时都不会再有 ON_START，只在上面 observer 里连 WS 会让首页一直停在
    // 「连接失败/连接中」。这里跟住当前页面，只要已登录且未连接就补一次连接。
    LaunchedEffect(currentDestination) {
        if (Request.hasToken() && !WebSocketManager.isConnected()) {
            WebSocketManager.connect(context)
        }
    }

    // ========== 强制保活服务 + 同步引擎 ==========
    // 键在 currentDestination 上而非 Unit：本 composable 首次进入组合时如果用户还没登录
    // （新装/退出登录后的正常路径，此时页面停在 LoginDestination），Request.hasToken()
    // 当场为 false，Unit-keyed 效果只会跑这一次，之后用户登录成功、导航切到 Home，
    // 这个块永远不会再执行——同步引擎/保活服务/更新检查全部静默不启动。
    // 每次目的地变化都重新看一眼 token，配合下面的 syncStarted 只让真正的启动逻辑跑一次，
    // 保证"登录完成后才第一次拿到 token"这条路径也能正确触发。
    var syncStarted by remember { mutableStateOf(false) }
    LaunchedEffect(currentDestination) {
        if (currentDestination?.hasRoute(LoginDestination::class) == true) syncStarted = false
        if (!syncStarted && Request.hasToken()) {
            syncStarted = true
            if (AppConfig.forceKeepAliveEnabled) {
                SyncKeepAliveService.start(context)
            }
            // autoSyncEnabled 的消费者：任务执行 + 探测上报 + 连接追赶
            if (AppConfig.autoSyncEnabled) {
                SyncEngine.start(context)
            }
            // 应用更新：监听 WS app_update 推送 + 启动时检查一次
            UpdateController.startObserving(context)
            UpdateController.checkForUpdate(context)
        }
    }

    val topLevel = TopLevelDestination.entries.firstOrNull { currentDestination?.hasRoute(it.route) == true }
    val preview = currentDestination?.hasRoute(PreviewDestination::class) == true
    val downloads by DownloadController.downloads.collectAsState()
    val active = downloads.filter { it.status == DownloadStatus.Downloading || it.status == DownloadStatus.Waiting }
    val signedInPage = currentDestination != null && !currentDestination.hasRoute(LoginDestination::class) &&
        !currentDestination.hasRoute(PermissionDestination::class)
    val upload = if (signedInPage) {
        val owner = remember(navBackStackEntry) { runCatching { navController.getBackStackEntry(HomeDestination) }.getOrNull() }
        owner?.let { androidx.lifecycle.viewmodel.compose.viewModel<com.sunyuanling.filesync.ui.viewModel.files.FileUploadViewModel>(it) }
    } else null
    val uploading = upload?.currentUploadProgress?.collectAsState()?.value
    val activity = context as? MainActivity
    LaunchedEffect(activity?.requestedPage, signedInPage) {
        if (activity != null && signedInPage && upload != null) {
            val action = activity.requestedPage ?: return@LaunchedEffect
            activity.requestedPage = null
            if (action == MainActivity.OPEN_SYNC_SETTINGS) {
                navController.navigate(com.sunyuanling.filesync.router.SyncSettingsDestination) { launchSingleTop = true }
            } else navController.navigate(TransferDestination) { launchSingleTop = true }
        }
    }
    val sharing = if (signedInPage) com.sunyuanling.filesync.ui.screen.files.visibleQuickTasks().filter { it.running } else emptyList()
    val taskCount = active.size + sharing.size + if (uploading == null) 0 else 1
    Scaffold(
        contentWindowInsets = if (preview) WindowInsets(0, 0, 0, 0) else WindowInsets.safeDrawing,
        bottomBar = {
            if (signedInPage && !preview) {
                Surface(color = MaterialTheme.colorScheme.surface) {
                    Column(Modifier.navigationBarsPadding()) {
                        if (taskCount > 0 && topLevel != TopLevelDestination.TRANSFERS) {
                            TextButton(
                                onClick = { navController.navigate(TransferDestination) { launchSingleTop = true } },
                                modifier = Modifier.fillMaxWidth()
                            ) {
                                sharing.firstOrNull()?.let { task ->
                                    Text("快传 " + sharing.size + " 项 · " + (task.percent?.let { "$it%" } ?: task.state), Modifier.weight(1f))
                                }
                                if (uploading != null) Text("上传 ${uploading.currentIndex}/${uploading.totalCount} · ${(uploading.progress*100).toInt()}%", Modifier.weight(1f))
                                if (active.isNotEmpty()) Text("下载 ${active.size} 项 · %.1f MB/s".format(active.sumOf { it.speed } / 1048576.0), Modifier.weight(1f))
                                Text("传输  ›")
                            }
                        }
                        if (topLevel != null) {
                            HorizontalDivider()
                            Row(Modifier.fillMaxWidth().heightIn(min = MobileLayout.navHeight)) {
                                TopLevelDestination.entries.forEach { dest ->
                                    val selected = topLevel == dest
                                    val tint = if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant
                                    Column(
                                        Modifier.weight(1f).selectable(selected, role = Role.Tab) {
                                            if (!selected) navController.navigate(dest.route.objectInstance!!) {
                                                popUpTo(HomeDestination) { saveState = true }
                                                launchSingleTop = true
                                                restoreState = true
                                            }
                                        }.heightIn(min = MobileLayout.navHeight),
                                        horizontalAlignment = Alignment.CenterHorizontally,
                                        verticalArrangement = Arrangement.Center
                                    ) {
                                        BadgedBox(badge = {
                                            if (dest == TopLevelDestination.TRANSFERS && taskCount > 0) {
                                                Badge { Text(taskCount.toString()) }
                                            }
                                        }) {
                                            Icon(dest.icon, null, Modifier.size(23.dp), tint = tint)
                                        }
                                        Text(dest.label, color = tint, style = MaterialTheme.typography.labelMedium)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    ) { padding ->
        AppNavHost(navController, Modifier.padding(padding).consumeWindowInsets(padding))
        UpdateDialog()
    }
}
