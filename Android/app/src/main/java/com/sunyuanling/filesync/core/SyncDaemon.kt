package com.sunyuanling.filesync.core

import android.content.Context
import android.net.LocalSocket
import android.net.LocalSocketAddress
import android.os.Process
import android.os.SystemClock
import android.util.Log
import org.json.JSONObject
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.File
import java.util.concurrent.TimeUnit

/** 只连接同一 UID 的本地套接字，每次连接处理一条命令，不通过命令行传递配置。 */
internal object SyncDaemon {
    private const val TAG = "SyncDaemon"
    private var retryAt = 0L
    private var launching = false
    fun home(ctx: Context) = File(ctx.noBackupFilesDir, "client_core")

    /** 只连接已有进程。套接字不存在或连接失败时返回 null，身份不符或报文异常时抛出错误。 */
    internal fun exchange(ctx: Context, input: JSONObject): JSONObject? {
        val path = File(home(ctx), "worker.sock")
        if (!path.exists()) return null
        LocalSocket().use { socket ->
            try { socket.connect(LocalSocketAddress(path.path, LocalSocketAddress.Namespace.FILESYSTEM)) }
            catch (_: java.io.IOException) { return null }
            socket.soTimeout = if (input.optString("op").startsWith("quick_")) 60000 else 10000
            check(socket.peerCredentials.uid == Process.myUid())
            val data = input.toString().toByteArray()
            require(data.size <= 524288)
            DataOutputStream(socket.outputStream).apply { writeInt(data.size); write(data); flush() }
            val reply = DataInputStream(socket.inputStream)
            val n = reply.readInt()
            require(n in 1..524288)
            return JSONObject(String(ByteArray(n).also { reply.readFully(it) }, Charsets.UTF_8))
        }
    }

    /** 暂停同步不退出宿主，快传和下载可能仍在执行。 */
    fun stop(ctx: Context) {
        val out = exchange(ctx, JSONObject().put("op", "stop")) ?: return
        check(out.optBoolean("stopped"))
    }

    /** UI 再次可见时允许立即发现刚授予的权限。 */
    @Synchronized fun refresh() { retryAt = 0 }

    /** 优先复用现有进程。启动失败后限制重试频率，返回 null 时由调用方选择本地执行。 */
    @Synchronized
    fun discover(ctx: Context): JSONObject? {
        val input = JSONObject().put("op","ping")
        exchange(ctx, input)?.let { return it }
        if (launching || SystemClock.elapsedRealtime() < retryAt) return null
        retryAt = SystemClock.elapsedRealtime() + 60000
        val bin = File(ctx.applicationInfo.nativeLibraryDir, "libfilesyncd.so")
        // AOSP 的 su 仅供 shell 调试。仅当应用本身能执行授权入口时尝试启动。
        if (System.getenv("PATH").orEmpty().split(':').none { File(it, "su").canExecute() }) return null
        // 授权管理器可能等待用户确认。不要在持有 Binder 路由锁时等待 su 返回。
        launching = true
        kotlin.concurrent.thread(name = "FileSyncLaunch") {
            try {
                if (launch(ctx, bin)) {
                    ClientCoreProvider.transfer(JSONObject().put("op", "transfer_status"))
                    ClientCoreProvider.checkNetwork(ctx)
                }
            } catch (e: Exception) {
                Log.w(TAG, "独立服务启动失败，保留应用内执行器", e)
            } finally {
                synchronized(this) { launching = false }
            }
        }
        return null
    }

    /** 仅用于启动由安装包提供的可执行文件。凭证、配置和任务均不经 shell 传递。 */
    private fun launch(ctx: Context, bin: File): Boolean {
        val root = home(ctx)
        if (!bin.canExecute() || (!root.isDirectory && !root.mkdirs())) {
            Log.w(TAG, "Missing installed service executable or private directory")
            return false
        }
        val gids = File("/proc/self/status").useLines { lines ->
            lines.first { it.startsWith("Groups:") }.substringAfter(":").trim()
                .split(Regex("\\s+")).joinToString(",") { it.toInt().toString() }
        }
        fun quote(path: File) = "'" + path.absolutePath.replace("'", "'\\''") + "'"
        val packageName = ctx.packageName.replace("'", "'\\''")
        val cmd = "exec ${quote(bin)} ${Process.myUid()} ${quote(root)} $gids '$packageName' </dev/null >/dev/null 2>&1"
        val launched = runCatching {
            val p = ProcessBuilder("su", "-c", cmd).start()
            p.outputStream.close()
            if (!p.waitFor(12, TimeUnit.SECONDS)) p.destroy()
            p.exitValue() == 0
        }.getOrDefault(false)
        if (launched) repeat(30) {
            Thread.sleep(50)
            if (exchange(ctx, JSONObject().put("op","ping")) != null) {
                refresh()
                return true
            }
        }
        Log.w(TAG, "Independent service unavailable, launch=$launched")
        return false
    }
}
