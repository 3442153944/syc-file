package com.sunyuanling.filesync.service

import android.app.*
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.Color
import android.graphics.Rect
import android.graphics.drawable.InsetDrawable
import android.content.res.Configuration
import android.graphics.PixelFormat
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.IBinder
import android.provider.Settings
import android.view.*
import android.widget.*
import com.sunyuanling.filesync.share.QuickShareActivity
import com.sunyuanling.filesync.share.QuickShareDropActivity
import com.sunyuanling.filesync.share.QuickShareController
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import com.sunyuanling.filesync.FileSyncApplication
import com.sunyuanling.filesync.R
import kotlin.math.abs

/** 用户开启的快传服务：可见通知、可移动投递窗；关闭窗口不丢弃正在上传的任务。 */
class QuickShareService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val appVisible get() = (application as FileSyncApplication).hasVisibleActivity
    private var window: LinearLayout? = null
    private lateinit var manager: WindowManager
    private lateinit var label: TextView
    private var progress: ProgressBar? = null
    private var details: LinearLayout? = null
    private var layout: WindowManager.LayoutParams? = null
    private enum class Edge { LEFT, RIGHT }
    private var dock: Edge? = null
    private var dragging = false
    private fun dp(value: Int) = (value * resources.displayMetrics.density + 0.5f).toInt()
    private fun maxX(width: Int) = (resources.displayMetrics.widthPixels - width).coerceAtLeast(0)
    private var awaitingImport = false
    private var dropSession = false
    private var importing = 0
    private var startedAt = 0L
    override fun onBind(intent: Intent?): IBinder? = null
    override fun onCreate() {
        super.onCreate()
        // 队列观察器会立即收到空快照，必须先设启动时间，防止前台通知建立前误停服务。
        startedAt = android.os.SystemClock.elapsedRealtime()
        manager = getSystemService(WindowManager::class.java)
        getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel(CHANNEL, "快传任务与悬浮窗", NotificationManager.IMPORTANCE_LOW))
        // 开关表示用户是否启用。应用内只临时隐藏，不关闭服务或重置拖动位置。
        scope.launch {
            appVisible.collectLatest { visible ->
                if (!visible) delay(200) // 旋转或切换 Activity 时避免闪现
                window?.visibility = if (visible) View.GONE else View.VISIBLE
            }
        }
        scope.launch {
            QuickShareController.tasks.collect { tasks ->
                val running = tasks.count { it.running }
                if (::label.isInitialized) label.text = if (running > 0) "快传 · $running 个任务\n拖入文件继续分享" else "FileSync 快传\n拖入文件或点此打开"
                val active = tasks.filter { it.running }
                val total = active.sumOf { it.size }
                progress?.progress = if (total > 0) (active.sumOf { it.sent } * 100 / total).toInt() else 0
                if (running > 0 && dropSession) awaitingImport = false
                if (running == 0 && !awaitingImport) dropSession = false
                expand(dragging || awaitingImport || (dropSession && running > 0))
                if (running == 0 && importing == 0 && window == null && android.os.SystemClock.elapsedRealtime() - startedAt > 10_000) stopSelf()
            }
        }
    }
    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        startedAt = android.os.SystemClock.elapsedRealtime()
        if (intent?.action == "stop") {
            QuickShareController.cancelAll(); hide(); stopSelf(); return START_NOT_STICKY
        }
        if (intent?.action == "hide") hide()
        val show = intent?.getBooleanExtra("overlay", false) == true && Settings.canDrawOverlays(this)
        val pending = PendingIntent.getActivity(this, 0, Intent(this, QuickShareActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val stop = PendingIntent.getService(this, 1, Intent(this, QuickShareService::class.java).setAction("stop"), PendingIntent.FLAG_IMMUTABLE)
        val notification = Notification.Builder(this, CHANNEL).setSmallIcon(android.R.drawable.stat_sys_upload)
            .setContentTitle("FileSync 快传").setContentText("点击查看队列与分享历史")
            .setContentIntent(pending).setOngoing(true).addAction(Notification.Action.Builder(null, "暂停并关闭", stop).build()).build()
        if (Build.VERSION.SDK_INT >= 34) startForeground(9031, notification,
            if (show || window != null) ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE else ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        else startForeground(9031, notification)
        if (show && window == null) show()
        intent?.clipData?.let { clip ->
            importing++
            scope.launch {
                try {
                    val uris = (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).uri }
                    QuickShareController.importUris(uris)
                } catch (e: CancellationException) { throw e }
                catch (e: Exception) { QuickShareController.reportError(e.message ?: "导入失败") }
                finally {
                    importing--
                    if (importing == 0 && window == null && QuickShareController.tasks.value.none { it.running }) stopSelf()
                }
            }
        }
        // 文件选择或暂存取消时也会退出空服务，活动任务则由队列观察器负责收尾。
        scope.launch { delay(15_000); if (importing == 0 && window == null && QuickShareController.tasks.value.none { it.running }) stopSelfResult(startId) }
        return START_NOT_STICKY
    }
    private fun show() {
        val density = resources.displayMetrics.density
        val params = WindowManager.LayoutParams((48 * density).toInt(), WindowManager.LayoutParams.WRAP_CONTENT,
            WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL,
            PixelFormat.TRANSLUCENT).apply { gravity = Gravity.TOP or Gravity.LEFT; x = 0; y = (180 * density).toInt() }
        val panel = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            visibility = if (appVisible.value) View.GONE else View.VISIBLE
        }
        val icon = ImageView(this).apply {
            // 仅使用透明前景，避免桌面自适应图标的底板和系统蒙版。
            setImageResource(R.mipmap.ic_launcher_foreground)
            scaleType = ImageView.ScaleType.FIT_CENTER
            contentDescription = "FileSync 快传悬浮图标"
        }
        label = TextView(this).apply { text = "FileSync 快传\n拖入文件或点此打开"; textSize = 14f; setTextColor(Color.WHITE); setPadding(8, 12, 8, 12) }
        val slop = ViewConfiguration.get(this).scaledTouchSlop
        var startX = 0f
        var startY = 0f
        var originX = 0
        var originY = 0
        var moved = false
        var initialEdge: Edge? = null
        fun reveal(edge: Edge, distance: Int) {
            dock = null
            val limit = maxX(dp(48))
            val inset = (distance - dp(24)).coerceIn(dp(24), maxOf(dp(24), limit))
            params.x = if (edge == Edge.LEFT) inset else limit - inset
            expand(false)
        }
        icon.setOnClickListener {
            val edge = dock
            if (edge != null) reveal(edge, 0)
            else startActivity(Intent(this, QuickShareActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        }
        icon.setOnTouchListener { view, event ->
            val dx = event.rawX - startX
            val dy = event.rawY - startY
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    startX = event.rawX
                    startY = event.rawY
                    originX = params.x
                    originY = params.y
                    moved = false
                    initialEdge = if (details?.visibility == View.VISIBLE) null else dock
                }
                MotionEvent.ACTION_MOVE, MotionEvent.ACTION_UP -> {
                    moved = moved || abs(dx) > slop || abs(dy) > slop
                    val edge = initialEdge
                    if (!moved) {
                        if (event.actionMasked == MotionEvent.ACTION_UP) view.performClick()
                        return@setOnTouchListener true
                    }
                    params.y = (originY + dy).toInt().coerceIn(0,
                        (resources.displayMetrics.heightPixels - panel.height).coerceAtLeast(0))
                    if (edge != null) {
                        val inward = if (edge == Edge.LEFT) dx else -dx
                        if (inward >= dp(16)) {
                            reveal(edge, inward.toInt())
                            initialEdge = null
                            originX = params.x
                            startX = event.rawX
                        }
                    } else {
                        params.x = (originX + dx).toInt().coerceIn(0, maxX(params.width))
                        if (event.actionMasked == MotionEvent.ACTION_UP && details?.visibility != View.VISIBLE) {
                            dock = when {
                                params.x <= dp(16) -> Edge.LEFT
                                maxX(params.width) - params.x <= dp(16) -> Edge.RIGHT
                                else -> null
                            }
                            expand(false)
                        }
                    }
                    manager.updateViewLayout(panel, params)
                }
            }
            true
        }
        panel.addView(icon, LinearLayout.LayoutParams((48 * density).toInt(), (48 * density).toInt()))
        details = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL; visibility = View.GONE
            addView(label)
            progress = ProgressBar(this@QuickShareService, null, android.R.attr.progressBarStyleHorizontal).apply { max = 100 }
            addView(progress, LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, (8 * density).toInt()))
            addView(Button(this@QuickShareService).apply { text = "查看队列与分享"; setOnClickListener {
                startActivity(Intent(this@QuickShareService, QuickShareActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            } })
            addView(Button(this@QuickShareService).apply { text = "关闭悬浮窗"; setOnClickListener { hide() } })
        }
        panel.addView(details)
        panel.setOnDragListener { _, event ->
            when (event.action) {
                DragEvent.ACTION_DRAG_STARTED -> true
                DragEvent.ACTION_DRAG_ENTERED -> { dragging = true; expand(true); label.text = "松开立即快传"; true }
                DragEvent.ACTION_DROP -> {
                    if (event.clipData == null) false else {
                        awaitingImport = true
                        dropSession = true
                        // 由 Activity 接收系统 DragAndDropPermissions，暂存完成前保持授权。
                        startActivity(Intent(this, QuickShareDropActivity::class.java)
                            .putExtra("drop", event).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                        scope.launch { delay(10_000); awaitingImport = false
                            expand(dropSession && QuickShareController.tasks.value.any { it.running }) }
                        true
                    }
                }
                DragEvent.ACTION_DRAG_ENDED, DragEvent.ACTION_DRAG_EXITED -> {
                    dragging = false
                    expand(awaitingImport || (dropSession && QuickShareController.tasks.value.any { it.running }))
                    true
                }
                else -> true
            }
        }
        dock = Edge.LEFT
        window = panel
        layout = params
        expand(false, force = true)
        manager.addView(panel, params)
        overlayState.value = true
    }
    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        expand(details?.visibility == View.VISIBLE, force = true)
    }

    private fun expand(value: Boolean, force: Boolean = false) {
        val panel = window ?: return
        val params = layout ?: return
        val edge = if (value) null else dock
        val width = dp(when { value -> 220; edge != null -> 20; else -> 48 })
        if (!force && params.width == width) return
        details?.visibility = if (value) View.VISIBLE else View.GONE
        panel.background = if (value) GradientDrawable().apply {
            setColor(Color.rgb(30, 51, 80))
            cornerRadius = dp(16).toFloat()
        } else null
        val icon = panel.getChildAt(0) as ImageView
        icon.layoutParams = LinearLayout.LayoutParams(minOf(width, dp(48)), dp(48))
        if (edge != null) {
            // 仅绘制窄条，留出手指触摸范围。系统返回手势只在小条所在位置让行。
            val bar = GradientDrawable().apply {
                setColor(Color.rgb(19, 134, 108))
                setStroke(dp(1), Color.argb(180, 255, 255, 255))
                cornerRadius = dp(4).toFloat()
            }
            val left = if (edge == Edge.LEFT) dp(2) else width - dp(8)
            icon.setImageDrawable(null)
            icon.background = InsetDrawable(bar, left, dp(5), width - left - dp(6), dp(5))
            icon.contentDescription = "展开快传悬浮图标"
        } else {
            icon.background = null
            // InsetDrawable 的不对称内边距会残留在 ImageView 上，展开时重新居中。
            val padding = dp(4)
            icon.setPadding(padding, padding, padding, padding)
            icon.setImageResource(R.mipmap.ic_launcher_foreground)
            icon.contentDescription = "FileSync 快传悬浮图标"
        }
        if (Build.VERSION.SDK_INT >= 29) {
            icon.systemGestureExclusionRects = if (edge == null) emptyList() else listOf(Rect(0, 0, width, dp(48)))
        }
        params.width = width
        params.x = when (dock) {
            Edge.LEFT -> 0
            Edge.RIGHT -> maxX(width)
            null -> params.x.coerceIn(0, maxX(width))
        }
        params.y = params.y.coerceIn(0, (resources.displayMetrics.heightPixels - dp(48)).coerceAtLeast(0))
        if (panel.isAttachedToWindow) manager.updateViewLayout(panel, params)
    }
    private fun hide() { window?.let { manager.removeView(it) }; window = null; layout = null; details = null; overlayState.value = false }
    override fun onDestroy() { hide(); scope.cancel(); super.onDestroy() }
    override fun onTimeout(startId: Int, fgsType: Int) { QuickShareController.cancelAll(); stopSelf() }
    companion object {
        private const val CHANNEL = "quick_share"
        private val overlayState = MutableStateFlow(false)
        val overlay = overlayState.asStateFlow()
        // 系统把临时读取权限授给前台服务，返回文件管理器或切换页面都可继续暂存。
        fun enqueue(context: Context, uris: List<android.net.Uri>) {
            require(uris.size in 1..100 && uris.all { it.scheme == "content" }) { "请选择 1–100 个可读取的文件" }
            val clip = android.content.ClipData.newRawUri("快传", uris.first())
            uris.drop(1).forEach { clip.addItem(android.content.ClipData.Item(it)) }
            context.startForegroundService(Intent(context, QuickShareService::class.java).apply {
                clipData = clip
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            })
        }
        fun start(context: Context, overlay: Boolean = false) {
            context.startForegroundService(Intent(context, QuickShareService::class.java).putExtra("overlay", overlay))
        }
        fun hideOverlay(context: Context) { context.startService(Intent(context, QuickShareService::class.java).setAction("hide")) }
    }
}
