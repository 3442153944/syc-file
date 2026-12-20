package com.sunyuanling.filesync.update

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.util.Log
import androidx.core.content.FileProvider
import android.content.pm.PackageInfo
import com.sunyuanling.filesync.AppConfig
import com.sunyuanling.filesync.api.ApiRoutes
import okhttp3.HttpUrl.Companion.toHttpUrl
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.CancellationException
import com.sunyuanling.filesync.api.update.UpdateApi
import com.example.filesync.data.sync.WebSocketManager
import com.example.filesync.data.sync.WsMessage
import com.sunyuanling.filesync.network.Request
import com.sunyuanling.filesync.util.RootHelper
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.contentOrNull
import okhttp3.Request as OkRequest
import java.io.File
import kotlin.coroutines.coroutineContext

object UpdateController {

    private const val TAG = "UpdateController"

    private val policy = UpdatePolicy()
    private val checks = Mutex()
    private val _available = MutableStateFlow<UpdatePolicy.Offer?>(null)
    internal val available = _available.asStateFlow()

    /** 下载/安装阶段状态。 */
    sealed interface DownloadState {
        data object Idle : DownloadState
        data class Downloading(val progress: Float?) : DownloadState
        data object Verifying : DownloadState
        data object ReadyToInstall : DownloadState
        data class Error(val message: String) : DownloadState
    }
    private val _downloadState = MutableStateFlow<DownloadState>(DownloadState.Idle)
    val downloadState: StateFlow<DownloadState> = _downloadState.asStateFlow()

    private val scope = CoroutineScope(Dispatchers.IO + SupervisorJob())
    private val json = Json { ignoreUnknownKeys = true; isLenient = true }

    @Volatile private var observing = false
    private val downloader by lazy {
        Request.client.newBuilder().followRedirects(false).followSslRedirects(false).build()
    }

    /** 本机 versionCode。 */
    fun currentVersionCode(context: Context): Long {
        return try {
            val info = context.packageManager.getPackageInfo(context.packageName, 0)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) info.longVersionCode
            else @Suppress("DEPRECATION") info.versionCode.toLong()
        } catch (e: Exception) {
            Log.w(TAG, "读取 versionCode 失败: ${e.message}")
            0L
        }
    }

    @Suppress("DEPRECATION")
    private fun PackageInfo.identity(): ApkIdentity {
        val modern = Build.VERSION.SDK_INT >= Build.VERSION_CODES.P
        val code = if (modern) longVersionCode else versionCode.toLong()
        val certs = if (modern) signingInfo?.apkContentsSigners else signatures
        return ApkIdentity(packageName, code, certs?.map { it.toCharsString() }?.toSet().orEmpty())
    }

    @Suppress("DEPRECATION")
    internal fun verifyArchive(context: Context, apk: File, expected: Long) {
        val flags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) PackageManager.GET_SIGNING_CERTIFICATES
            else PackageManager.GET_SIGNATURES
        val pm = context.packageManager
        val installed = pm.getPackageInfo(context.packageName, flags).identity()
        val candidate = pm.getPackageArchiveInfo(apk.absolutePath, flags)?.identity() ?: error("无法解析安装包")
        candidate.checkUpgrade(installed, expected)
    }

    /** 启动 WS app_update 监听（幂等）。发布事件到达即触发一次检查。 */
    @Synchronized
    fun startObserving(context: Context) {
        if (observing) return
        observing = true
        val appContext = context.applicationContext
        scope.launch {
            WebSocketManager.events.collect { msg ->
                if (msg is WsMessage.Text && isAppUpdateEvent(msg.content)) {
                    Log.i(TAG, "收到 WS app_update 推送，触发检查")
                    checkForUpdate(appContext)
                }
            }
        }
    }

    private fun isAppUpdateEvent(text: String): Boolean {
        return try {
            val obj = json.parseToJsonElement(text).jsonObject
            val type = obj["type"]?.jsonPrimitive?.contentOrNull
            type == "app_update"
        } catch (e: Exception) {
            false
        }
    }

    /** 自动检查和手动检查共享同一请求流程，避免旧请求覆盖新发布。 */
    fun checkForUpdate(context: Context) {
        val app = context.applicationContext
        scope.launch { checkNow(app, manual = false) }
    }

    internal suspend fun checkNow(context: Context, manual: Boolean): Result<Boolean> = checks.withLock {
        try {
            val server = AppConfig.getConfiguredBaseUrl()
            val installed = currentVersionCode(context)
            check(installed > 0) { "无法读取本机版本" }
            val response = UpdateApi.check(installed).getOrThrow()
            check(response.code == 200) { "检查更新失败，状态码 ${response.code}" }
            val checkResult = requireNotNull(response.data) { "更新信息为空" }
            check(server == AppConfig.getConfiguredBaseUrl()) { "服务器已切换，请重新检查" }
            val next = synchronized(this) {
                val next = policy.apply(server, installed, checkResult, manual)
                if (_available.value != next) {
                    _downloadState.value = DownloadState.Idle
                    _available.value = next
                }
                next
            }
            Result.success(next != null)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Log.w(TAG, "检查更新失败，保留当前提示")
            Result.failure(e)
        }
    }

    @Synchronized
    fun dismiss() {
        val busy = downloadState.value is DownloadState.Downloading || downloadState.value is DownloadState.Verifying
        if (!policy.dismiss(busy)) return
        _available.value = null
        _downloadState.value = DownloadState.Idle
    }

    private val downloads = Mutex()

    /** 仅下载当前服务器当前版本，撤回或替换后丢弃迟到的回调。 */
    @Synchronized
    fun downloadAndInstall(context: Context) {
        val app = context.applicationContext
        val offer = _available.value ?: return
        if (downloadState.value is DownloadState.Downloading || downloadState.value is DownloadState.Verifying) return
        _downloadState.value = DownloadState.Downloading(null)
        scope.launch {
            downloads.withLock {
                try {
                    if (_available.value != offer) return@withLock
                    // 服务端撤回发布时没有 WS 广播。重新确认可解除已撤回的强制提示，
                    // 同时禁止把用户对旧版的点击沿用到刚刚发布的另一个版本。
                    if (!checkNow(app, manual = true).getOrThrow() || _available.value != offer) return@withLock
                    val token = Request.getToken() ?: error("登录已失效，请重新登录")
                    val base = AppConfig.getBaseUrl()
                    check(offer.server == AppConfig.getConfiguredBaseUrl()) { "服务器已切换，请重新检查" }
                    val release = offer.release
                    val url = ("$base/v1" + ApiRoutes.FILE_DOWNLOAD).toHttpUrl().newBuilder()
                        .addQueryParameter("path", release.filePath)
                        .addQueryParameter("name", release.fileName).build()
                    val request = OkRequest.Builder().url(url).header("Token", token)
                        .header("Device-Id", Request.deviceId()).build()
                    val job = coroutineContext
                    val apk = UpdateDownload(downloader, File(app.cacheDir, "update")).fetch(release, request,
                        progress = { p ->
                            job.ensureActive()
                            if (!publish(offer, DownloadState.Downloading(p))) throw CancellationException()
                        },
                        verifying = {
                            if (!publish(offer, DownloadState.Verifying)) throw CancellationException()
                        })
                    verifyArchive(app, apk, release.versionCode)
                    if (!publish(offer, DownloadState.Verifying)) return@withLock
                    // 仅对通过同包、同签名、严格升版校验的包尝试覆盖安装。
                    // 通过标准输入传递 APK，不写入公共临时路径，失败交由系统确认。
                    if (!app.packageName.endsWith(".runtime.meshtest") && RootHelper.checkRootAccess() &&
                        publish(offer, DownloadState.Verifying)) {
                        val output = RootHelper.executeRootCommand(
                            "pm install -r -S ${apk.length()} < '${apk.absolutePath}'"
                        ).getOrNull()
                        if (output?.trim() == "Success") {
                            publish(offer, DownloadState.ReadyToInstall)
                            return@withLock
                        }
                    }
                    withContext(Dispatchers.Main) {
                        if (publish(offer, DownloadState.ReadyToInstall)) launchInstall(app, apk)
                    }
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    val message = when (e) {
                        is IllegalArgumentException, is IllegalStateException -> e.message
                        else -> null
                    }
                    publish(offer, DownloadState.Error(message ?: "更新失败，请检查网络和可用空间后重试"))
                }
            }
        }
    }

    @Synchronized
    private fun publish(offer: UpdatePolicy.Offer, state: DownloadState): Boolean {
        if (_available.value != offer) return false
        if (offer.server != AppConfig.getConfiguredBaseUrl()) {
            _downloadState.value = DownloadState.Error("服务器已切换，请重新检查")
            return false
        }
        _downloadState.value = state
        return true
    }

    private fun launchInstall(context: Context, apk: File) {
        try {
            // Android 8.0+ 需"安装未知应用"授权；未授权则先引导到设置页
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O &&
                !context.packageManager.canRequestPackageInstalls()
            ) {
                val settings = Intent(
                    Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                    Uri.parse("package:${context.packageName}")
                ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                context.startActivity(settings)
                return // 授权后用户点击继续安装，复用已校验的缓存。
            }
            val apkUri: Uri = FileProvider.getUriForFile(
                context, "${context.packageName}.fileprovider", apk
            )
            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(apkUri, "application/vnd.android.package-archive")
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            context.startActivity(intent)
        } catch (e: Exception) {
            Log.e(TAG, "拉起安装失败: ${e.message}", e)
            _downloadState.value = DownloadState.Error("拉起安装失败：${e.message}")
        }
    }
}
