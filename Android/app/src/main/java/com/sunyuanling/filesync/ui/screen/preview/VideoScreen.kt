package com.sunyuanling.filesync.ui.screen.preview

import android.app.Activity
import android.content.pm.ActivityInfo
import android.content.res.Configuration
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.media3.common.*
import androidx.media3.common.util.UnstableApi
import androidx.media3.ui.AspectRatioFrameLayout
import androidx.media3.ui.PlayerView
import kotlinx.coroutines.delay
import kotlin.math.abs
import kotlin.math.roundToInt

private fun timeLabel(ms: Long): String {
    val sec = ms.coerceAtLeast(0) / 1000
    return if (sec >= 3600) "%d:%02d:%02d".format(sec/3600, sec/60%60, sec%60)
    else "%02d:%02d".format(sec/60, sec%60)
}

@androidx.annotation.OptIn(UnstableApi::class)
@Composable
internal fun VideoScreen(
    url: String, title: String, downloadProgress: Int?,
    onBack: () -> Unit, download: () -> Unit, transfers: () -> Unit
) {
    val activity = LocalContext.current as Activity
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val window = activity.window
    val player = remember(url) { previewPlayer(activity) }
    var full by rememberSaveable { mutableStateOf(false) }
    val originalOrientation = rememberSaveable { activity.requestedOrientation }
    val openedPortrait = rememberSaveable { activity.resources.configuration.orientation == Configuration.ORIENTATION_PORTRAIT }
    var enteredFull by rememberSaveable { mutableStateOf(false) }
    var visible by remember { mutableStateOf(true) }
    var playing by remember { mutableStateOf(false) }
    var buffering by remember { mutableStateOf(true) }
    var failure by remember { mutableStateOf<String?>(null) }
    var position by rememberSaveable { mutableLongStateOf(0L) }
    var resume by rememberSaveable { mutableStateOf(true) }
    var duration by remember { mutableLongStateOf(0L) }
    var drag by remember { mutableStateOf<Long?>(null) }
    var hint by remember { mutableStateOf<String?>(null) }
    var menu by remember { mutableStateOf("") }
    var speed by rememberSaveable { mutableFloatStateOf(1f) }
    var zoom by rememberSaveable { mutableStateOf(false) }
    var interaction by remember { mutableIntStateOf(0) }
    val accent = Color(0xFF60D6B1)
    fun back() {
        if (full) full = false else onBack()
    }
    fun seek(ms: Long) {
        if (duration <= 0) return
        position = ms.coerceIn(0, duration)
        player.seekTo(position)
        interaction++
    }
    fun toggle() {
        if (player.playbackState == Player.STATE_ENDED) {
            seek(0)
            player.play()
        } else if (player.playWhenReady) player.pause() else player.play()
        visible = true
        interaction++
    }
    BackHandler { back() }
    LaunchedEffect(full) {
        if (full) enteredFull = true
        activity.requestedOrientation = when {
            full -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
            enteredFull && openedPortrait -> ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
            else -> originalOrientation
        }
    }
    DisposableEffect(player, lifecycle) {
        val bars = WindowCompat.getInsetsController(window, window.decorView)
        val previousBehavior = bars.systemBarsBehavior
        val originalBrightness = window.attributes.screenBrightness
        bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        bars.hide(WindowInsetsCompat.Type.systemBars())
        val listener = object : Player.Listener {
            override fun onIsPlayingChanged(isPlaying: Boolean) {
                playing = isPlaying
                if (!isPlaying) visible = true
            }
            override fun onPlaybackStateChanged(state: Int) {
                buffering = state == Player.STATE_BUFFERING
                duration = player.duration.coerceAtLeast(0)
                if (state == Player.STATE_ENDED) visible = true
            }
            override fun onPlayerError(error: PlaybackException) {
                failure = when (error.errorCode) {
                    PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED,
                    PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT -> "网络连接失败"
                    PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS -> "视频请求失败，请检查登录状态和文件权限"
                    PlaybackException.ERROR_CODE_DECODING_FAILED,
                    PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED -> "设备无法解码该视频"
                    else -> "播放失败（${error.errorCodeName}）"
                }
                buffering = false
                visible = true
            }
        }
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_PAUSE -> {
                    resume = player.playWhenReady
                    position = player.currentPosition
                    player.pause()
                }
                Lifecycle.Event.ON_RESUME -> if (resume) player.play()
                else -> Unit
            }
        }
        player.addListener(listener)
        player.setMediaItem(MediaItem.fromUri(url), position)
        player.setPlaybackSpeed(speed)
        player.prepare()
        player.playWhenReady = resume
        lifecycle.addObserver(observer)
        onDispose {
            lifecycle.removeObserver(observer)
            player.removeListener(listener)
            player.release()
            window.attributes = window.attributes.apply { screenBrightness = originalBrightness }
            bars.show(WindowInsetsCompat.Type.systemBars())
            bars.systemBarsBehavior = previousBehavior
            if (!activity.isChangingConfigurations) activity.requestedOrientation = originalOrientation
        }
    }
    LaunchedEffect(visible, playing, menu, drag, interaction, hint) {
        if (visible && playing && menu.isEmpty() && drag == null && hint == null) {
            delay(3200)
            visible = false
        }
    }
    LaunchedEffect(player) {
        while (true) {
            position = player.currentPosition
            delay(if (visible) 250 else 1000)
        }
    }
    Box(Modifier.fillMaxSize().background(Color.Black), contentAlignment = Alignment.Center) {
        AndroidView(
            factory = { ctx -> PlayerView(ctx).apply { useController = false; this.player = player } },
            update = {
                it.keepScreenOn = playing
                it.resizeMode = if (zoom) AspectRatioFrameLayout.RESIZE_MODE_ZOOM else AspectRatioFrameLayout.RESIZE_MODE_FIT
            }, modifier = Modifier.fillMaxSize()
        )
        Box(Modifier.fillMaxSize().pointerInput(player) {
            detectTapGestures(
                onTap = { visible = !visible },
                onDoubleTap = {
                    when {
                        it.x < size.width / 3f -> seek(player.currentPosition - 10000)
                        it.x > size.width * 2f / 3 -> seek(player.currentPosition + 10000)
                        else -> toggle()
                    }
                    visible = true
                },
                onLongPress = { player.setPlaybackSpeed(2f); hint = "2× 快进" },
                onPress = {
                    try { tryAwaitRelease() } finally {
                        if (hint == "2× 快进") { player.setPlaybackSpeed(speed); hint = null }
                    }
                }
            )
        }.pointerInput(player) {
            var x = 0f
            var y = 0f
            var start = 0L
            var brightness = 0f
            var volume = 0f
            var mode = 0
            var left = false
            detectDragGestures(
                onDragStart = {
                    x = 0f; y = 0f; mode = 0
                    left = it.x < size.width / 2
                    start = player.currentPosition
                    brightness = window.attributes.screenBrightness.takeIf { b -> b >= 0 } ?: .5f
                    volume = player.volume
                },
                onDragEnd = { drag?.let { seek(it) }; drag = null; hint = null },
                onDragCancel = { drag = null; hint = null }
            ) { change, delta ->
                change.consume()
                x += delta.x; y -= delta.y
                if (mode == 0) mode = if (abs(x) > abs(y)) 1 else if (left) 2 else 3
                when (mode) {
                    1 -> {
                        drag = (start + x / size.width * minOf(duration, 180000L)).toLong().coerceIn(0, duration)
                        hint = timeLabel(drag ?: start)
                    }
                    2 -> {
                        val level = (brightness + y / size.height).coerceIn(.03f, 1f)
                        window.attributes = window.attributes.apply { screenBrightness = level }
                        hint = "亮度 ${(level * 100).roundToInt()}%"
                    }
                    else -> {
                        player.volume = (volume + y / size.height).coerceIn(0f, 1f)
                        hint = "音量 ${(player.volume * 100).roundToInt()}%"
                    }
                }
            }
        })
        CompositionLocalProvider(LocalContentColor provides Color.White) {
            if (visible || failure != null) {
                Row(Modifier.align(Alignment.TopCenter).fillMaxWidth()
                    .background(Brush.verticalGradient(listOf(Color.Black.copy(.78f), Color.Transparent)))
                    .displayCutoutPadding().padding(start = 4.dp, end = 6.dp, top = 5.dp, bottom = 15.dp),
                    verticalAlignment = Alignment.CenterVertically) {
                    IconButton({ back() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "返回") }
                    Text(title, Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.MiddleEllipsis,
                        style = MaterialTheme.typography.titleSmall)
                    IconButton(if (downloadProgress == null) download else transfers) {
                        if (downloadProgress == null) Icon(Icons.Default.Download, "下载视频")
                        else Box(contentAlignment = Alignment.Center) {
                            CircularProgressIndicator({ downloadProgress / 100f }, Modifier.size(32.dp), color = accent, strokeWidth = 2.dp)
                            Text("$downloadProgress", style = MaterialTheme.typography.labelSmall)
                        }
                    }
                    Box {
                        IconButton({ menu = "options" }) { Icon(Icons.Default.MoreVert, "播放选项") }
                        DropdownMenu(menu == "options", { menu = "" }) {
                            DropdownMenuItem({ Text(if (zoom) "适应屏幕" else "裁剪填充") }, { zoom = !zoom; menu = "" })
                            DropdownMenuItem({ Text("传输列表") }, { menu = ""; transfers() })
                            player.currentTracks.groups.filter { it.type == C.TRACK_TYPE_AUDIO || it.type == C.TRACK_TYPE_TEXT }.forEach { group ->
                                for (i in 0 until group.length) {
                                    val format = group.getTrackFormat(i)
                                    val kind = if (group.type == C.TRACK_TYPE_AUDIO) "音轨" else "字幕"
                                    DropdownMenuItem({ Text("$kind · ${format.label ?: format.language ?: (i+1)}" + if (group.isTrackSelected(i)) " ✓" else "") }, {
                                        player.trackSelectionParameters = player.trackSelectionParameters.buildUpon()
                                            .setTrackTypeDisabled(group.type, false)
                                            .setOverrideForType(TrackSelectionOverride(group.mediaTrackGroup, i)).build()
                                        menu = ""
                                    }, enabled = group.isTrackSupported(i))
                                }
                            }
                            if (player.currentTracks.isTypeSupported(C.TRACK_TYPE_TEXT)) {
                                DropdownMenuItem({ Text("关闭字幕") }, {
                                    player.trackSelectionParameters = player.trackSelectionParameters.buildUpon()
                                        .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true).build()
                                    menu = ""
                                })
                            }
                        }
                    }
                }
                if (failure == null && !buffering && hint == null) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(24.dp)) {
                        IconButton({ seek(position - 10000) }) { Icon(Icons.Default.Replay10, "后退 10 秒", Modifier.size(30.dp)) }
                        IconButton({ toggle() }, Modifier.size(60.dp).background(Color.Black.copy(.55f), CircleShape)) {
                            Icon(if (playing) Icons.Default.Pause else Icons.Default.PlayArrow,
                                if (playing) "暂停" else "播放", Modifier.size(38.dp))
                        }
                        IconButton({ seek(position + 10000) }) { Icon(Icons.Default.Forward10, "前进 10 秒", Modifier.size(30.dp)) }
                    }
                }
                Column(Modifier.align(Alignment.BottomCenter).fillMaxWidth()
                    .background(Brush.verticalGradient(listOf(Color.Transparent, Color.Black.copy(.85f))))
                    .displayCutoutPadding().padding(horizontal = 16.dp, vertical = 6.dp)) {
                    Slider(value = (drag ?: position).toFloat().coerceIn(0f, duration.coerceAtLeast(1).toFloat()),
                        onValueChange = { drag = it.toLong() }, valueRange = 0f..duration.coerceAtLeast(1).toFloat(),
                        onValueChangeFinished = { drag?.let { seek(it) }; drag = null }, enabled = duration > 0,
                        colors = SliderDefaults.colors(thumbColor = accent, activeTrackColor = accent, inactiveTrackColor = Color.White.copy(.28f)))
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(timeLabel(drag ?: position) + "  /  " + timeLabel(duration), Modifier.weight(1f), style = MaterialTheme.typography.bodySmall)
                        Box {
                            TextButton({ menu = "speed" }) { Text("$speed×", color = Color.White) }
                            DropdownMenu(menu == "speed", { menu = "" }) {
                                listOf(.5f, .75f, 1f, 1.25f, 1.5f, 2f).forEach { rate ->
                                    DropdownMenuItem({ Text("$rate×") }, { speed = rate; player.setPlaybackSpeed(rate); menu = "" })
                                }
                            }
                        }
                        IconButton({ full = !full }) {
                            Icon(if (full) Icons.Default.FullscreenExit else Icons.Default.Fullscreen, if (full) "退出全屏" else "全屏")
                        }
                    }
                }
            }
            if (hint != null) Text(hint.orEmpty(), Modifier.background(Color.Black.copy(.7f), CircleShape).padding(14.dp))
            else if (failure != null) Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Text(failure.orEmpty())
                Button({ failure = null; player.prepare(); player.play() }) { Text("重试") }
            }
            else if (buffering) CircularProgressIndicator(color = accent)
        }
    }
}
