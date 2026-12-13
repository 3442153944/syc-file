package com.sunyuanling.filesync

import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.sunyuanling.filesync.api.file.ChunkedUploader.PlannerNode
import com.sunyuanling.filesync.core.CoreDownloader
import com.sunyuanling.filesync.ui.screen.preview.previewPlayer
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.security.MessageDigest
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Emulator fixture port is supplied by the host. No account or real files required. */
@RunWith(AndroidJUnit4::class)
class DownloadDeviceTest {
    private val inst = InstrumentationRegistry.getInstrumentation()
    private val args = InstrumentationRegistry.getArguments()
    private fun base(): String {
        val port = args.getString("fixturePort")?.toIntOrNull()
        assumeTrue(port != null)
        return "http://10.0.2.2:$port"
    }

    @Test fun dynamicRanges() {
        val host = base()
        val file = File.createTempFile("ranges", ".bin", inst.targetContext.cacheDir)
        try {
            val nodes = listOf(PlannerNode("active", host), PlannerNode("other", "$host/other"),
                PlannerNode("wrong", "$host/wrong"))
            runBlocking {
                withTimeout(60000) {
                    CoreDownloader.download("$host/v1/file/download?name=test", file.path, nodes = nodes)
                }
            }
            val sha = MessageDigest.getInstance("SHA-256")
            file.inputStream().use {
                val buf = ByteArray(65536)
                while (true) {
                    val n = it.read(buf)
                    if (n == -1) break
                    sha.update(buf, 0, n)
                }
            }
            assertEquals(args.getString("sha"), sha.digest().joinToString("") { "%02x".format(it) })
        } finally { file.delete() }
    }

    @Test fun damagedContentCannotReplaceExistingFile() {
        val host = base()
        val target = File.createTempFile("existing", ".bin", inst.targetContext.cacheDir)
        try {
            target.writeText("keep")
            val error = runCatching {
                runBlocking {
                    withTimeout(60000) {
                        CoreDownloader.download("$host/v1/file/download?name=damaged", target.path,
                            nodes = listOf(PlannerNode("active", host)))
                    }
                }
            }.exceptionOrNull()
            assertTrue(error?.message.orEmpty(), error?.message?.contains("BLAKE3") == true)
            assertEquals("keep", target.readText())
        } finally { target.delete() }
    }

    @Test fun videoStream() {
        val host = base()
        val ready = CountDownLatch(1)
        val frame = CountDownLatch(1)
        val texture = android.graphics.SurfaceTexture(false)
        val surface = android.view.Surface(texture)
        var error: String? = null
        lateinit var player: androidx.media3.exoplayer.ExoPlayer
        inst.runOnMainSync {
            player = previewPlayer(inst.targetContext)
            player.setVideoSurface(surface)
            player.addListener(object : Player.Listener {
                override fun onRenderedFirstFrame() { frame.countDown() }
                override fun onPlayerError(e: PlaybackException) {
                    error = e.errorCodeName
                    ready.countDown()
                }
                override fun onPlaybackStateChanged(state: Int) {
                    if (state == Player.STATE_ENDED) ready.countDown()
                }
            })
            player.setMediaItem(MediaItem.fromUri("$host/v1/file/download?name=video.mp4"))
            player.prepare()
            player.play()
        }
        try {
            assertTrue(ready.await(20, TimeUnit.SECONDS))
            assertNull(error)
            assertEquals("未渲染首帧", 0L, frame.count)
        } finally {
            inst.runOnMainSync { player.release() }
            surface.release()
            texture.release()
        }
    }
}
