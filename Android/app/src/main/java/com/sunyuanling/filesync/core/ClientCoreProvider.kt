package com.sunyuanling.filesync.core

import android.content.Context
import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.net.Uri
import android.os.Binder
import android.os.Bundle
import android.os.Process
import org.json.JSONObject
import java.io.File

/** 应用私有的 Binder 入口，统一为两种运行模式执行网络策略。 */
class ClientCoreProvider : ContentProvider() {
    private external fun nativeTransfer(input: String): String?
    private external fun nativeSync(input: String): String?
    private external fun nativeAuthenticate(input: String): String?

    companion object {
        @Volatile internal var foreground = false
        private var owner: ClientCoreProvider? = null
        private var applied = -1L
        private var suspended = false
        private var savedNotice: String? = null

        /** 通知和界面共用同一条执行路径，避免观察队列的动作抢占独立服务的文件锁。 */
        internal fun transfer(input: JSONObject): JSONObject {
            val provider = host()
            val ctx = requireNotNull(provider.context)
            check(SyncCore.available) { "传输核心不可用" }
            input.put("root", SyncDaemon.home(ctx).path)
            val result = provider.transferCommand(ctx, input)
            check(!result.has("error")) { result.optString("error") }
            return result
        }

        private fun host() = requireNotNull(owner)
        /** 串行提交配置变更。任务失效时停止旧实例，清除已应用的版本以便下次重新加载。 */
        @Synchronized
        fun state(input: JSONObject): JSONObject {
            val service = host()
            val value = service.native(input)
            check(!value.has("error")) { value.optString("error") }
            if (input.optString("op") in setOf("control", "preferences", "forget", "map")) {
                if (!value.optBoolean("ready") && (applied >= 0 || input.optString("op") in setOf("control","forget"))) {
                    service.halt(requireNotNull(service.context))
                }
                savedNotice = null
                applied = -1
            }
            return value
        }

        /** 核对网络限制与配置版本。网络恢复或观察失败时重新加载任务，通知快照携带原版本号。 */
        @Synchronized
        fun checkNetwork(ctx: Context, scan: Boolean = false, initial: String? = null): JSONObject {
            val plan = state(JSONObject().put("op","plan"))
            val notice = plan.optJSONObject("notice") ?: JSONObject().put("title","私有云后台服务")
            if (!plan.optBoolean("ready")) {
                val pid = SyncDaemon.exchange(ctx, JSONObject().put("op","ping"))?.optInt("daemon_pid") ?: 0
                return plan.put("daemon_pid",pid).put("notice", notice.put("details","当前无自动同步任务"))
            }
            val cm = ctx.getSystemService(android.net.ConnectivityManager::class.java)
            val caps = cm.getNetworkCapabilities(cm.activeNetwork)
            val allowed = caps?.hasTransport(android.net.NetworkCapabilities.TRANSPORT_WIFI) == true ||
                caps?.hasTransport(android.net.NetworkCapabilities.TRANSPORT_ETHERNET) == true
            if (plan.optBoolean("wifi_only") && !allowed) {
                if (!suspended) host().halt(ctx)
                suspended = true
                return plan.put("waiting",true).put("notice", notice.put("details","等待 Wi-Fi 或以太网"))
            }
            val service = host()
            val revision = plan.getLong("revision")
            val recover = applied != revision || suspended || scan || !service.local
            val request = JSONObject().put("op", if (recover) "recover" else "observe")
                .put("wifi_only",plan.optBoolean("wifi_only"))
                .put("scan",scan).put("initial_token",initial).put("root",SyncDaemon.home(ctx).path)
            var status = JSONObject(service.dispatch(ctx,request))
            if (status.has("error") && !recover) {
                status = JSONObject(service.dispatch(ctx,request.put("op","recover")))
            }
            val snapshot = status.optJSONObject("notice")
            if (snapshot != null && !status.optBoolean("busy") && snapshot.toString() != savedNotice) {
                val saved = service.native(JSONObject().put("op","snapshot").put("revision",revision).put("notice",snapshot))
                if (!saved.has("error")) savedNotice = snapshot.toString()
            }
            if (!status.has("error")) {
                applied = revision
                suspended = false
            }
            status.put("active",true).put("ready",true)
            return status
        }

        @Synchronized
        fun suspendWorker(ctx: Context) {
            // 通知进程被回收不应停止已接管任务的独立宿主。用户主动暂停由 control 处理。
            if (!foreground && host().local) host().halt(ctx)
        }

        /** 将界面请求转换为后台操作。安装时先保存配置，再根据当前网络决定能否运行。 */
        @Synchronized
        private fun execute(provider: ClientCoreProvider, ctx: android.content.Context, input: JSONObject): String {
            val op = input.optString("op")
            if (op == "ws_detach") {
                if (!provider.local) SyncDaemon.exchange(ctx, input)?.let { return it.toString() }
                return provider.native(input).toString()
            }
            if (op == "ws_poll") return provider.dispatch(ctx, input)
            if (op == "stop") {
                state(JSONObject().put("op","forget"))
                return """{"stopped":true}"""
            }
            if (op == "install") {
                val token = input.getJSONObject("config").optString("token")
                state(input)
                return checkNetwork(ctx,input.optBoolean("scan"),token).toString()
            }
            if (op == "monitor") {
                val status = checkNetwork(ctx,input.optBoolean("scan"))
                if (status.optBoolean("waiting") || !status.optBoolean("ready") || status.has("error")) return status.toString()
                val poll = JSONObject().put("op","poll").put("root", SyncDaemon.home(ctx).path)
                return if (provider.local) provider.native(poll).toString()
                    else requireNotNull(SyncDaemon.exchange(ctx,poll)).toString()
            }
            return provider.dispatch(ctx, input)
        }
    }

    private fun native(request: JSONObject): JSONObject {
        check(SyncCore.available)
        request.put("root",SyncDaemon.home(requireNotNull(context)).path)
        return JSONObject(requireNotNull(nativeSync(request.toString())))
    }

    /** 停止两种执行方式并清除本地版本缓存，保留已落盘配置供网络恢复后重用。 */
    @Synchronized
    private fun halt(ctx: android.content.Context) {
        SyncDaemon.stop(ctx)
        local = false
        applied = -1
        nativeSync(JSONObject().put("op", "stop").put("root", SyncDaemon.home(ctx).path).toString())
    }

    @Volatile private var local = false
    private var remotePid = 0
    private var released = false

    private fun localQueue(ctx: Context, op: String): JSONObject {
        val command = JSONObject().put("op", op).put("root", SyncDaemon.home(ctx).path)
        return JSONObject(requireNotNull(nativeTransfer(command.toString())))
    }

    /** 先确认对端协议，再交还本地写锁。未收到接管确认时禁止向两端重复投递同一条任务。 */
    @Synchronized
    private fun attach(ctx: Context): Boolean {
        val peer = SyncDaemon.discover(ctx)
        if (peer == null) {
            remotePid = 0
            if (released) {
                val restored = localQueue(ctx, "transfer_restore")
                check(!restored.has("error")) { restored.optString("error") }
                released = false
            }
            return false
        }
        check(peer.optInt("protocol") == 2) { "后台服务版本不一致，请等待升级完成" }
        val pid = peer.getInt("daemon_pid")
        if (remotePid == pid && peer.optBoolean("attached") && !local) return true
        if (!released) {
            val reply = localQueue(ctx, "transfer_release")
            check(reply.optBoolean("released")) { reply.optString("error", "传输队列未释放") }
            released = true
        }
        if (local) {
            val stopped = native(JSONObject().put("op","stop"))
            check(stopped.optBoolean("stopped"))
            local = false
        }
        val ack = requireNotNull(SyncDaemon.exchange(ctx, JSONObject().put("op","attach")))
        check(ack.optBoolean("ok") && ack.optInt("daemon_pid") == pid) { ack.optString("error", "独立服务接管失败") }
        remotePid = pid
        return true
    }

    /** 慢速快传管理请求在选定宿主后解除路由锁，避免阻塞同步心跳。 */
    private fun transferCommand(ctx: Context, input: JSONObject): JSONObject {
        if (input.optString("op").startsWith("quick_")) {
            return if (attach(ctx)) requireNotNull(SyncDaemon.exchange(ctx,input))
                else JSONObject(requireNotNull(nativeTransfer(input.toString())))
        }
        synchronized(this) {
            if (attach(ctx)) return requireNotNull(SyncDaemon.exchange(ctx,input))
            return JSONObject(requireNotNull(nativeTransfer(input.toString())))
        }
    }

    /** 直接复用已接管的独立宿主。无授权时仍可使用进程内执行器。 */
    @Synchronized
    private fun dispatch(ctx: Context, request: JSONObject): String {
        if (attach(ctx)) return requireNotNull(SyncDaemon.exchange(ctx, request)).toString()
        local = true
        return requireNotNull(nativeSync(request.toString()))
    }

    override fun onCreate(): Boolean { owner = this; return true }

    override fun call(method: String, arg: String?, extras: Bundle?): Bundle {
        check(Binder.getCallingUid() == Process.myUid())
        val reply = Bundle().apply { putInt("pid", Process.myPid()) }
        if (method == "status") return reply.apply { putBoolean("foreground", foreground) }
        require(method in setOf("authenticate", "sync", "runtime", "transfer") && arg != null && arg.length <= 128 * 1024)
        check(SyncCore.available) { "客户端核心不可用" }
        val input = JSONObject(arg).put("root", File(requireNotNull(context).noBackupFilesDir, "client_core").absolutePath)
        val data = when (method) {
            "transfer" -> {
                if (input.remove("refresh_host") == true) SyncDaemon.refresh()
                transferCommand(requireNotNull(context), input).toString()
            }
            "runtime" -> state(input).toString()
            "sync" -> execute(this, requireNotNull(context), input)
            else -> nativeAuthenticate(input.toString())
        } ?: error("后台命令失败")
        require(data.length <= 128 * 1024)
        return reply.apply { putString("response", data) }
    }

    override fun getType(uri: Uri): String? = null
    override fun query(uri: Uri, projection: Array<out String>?, selection: String?,
                       selectionArgs: Array<out String>?, sortOrder: String?): Cursor? = null
    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?) = 0
    override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<out String>?) = 0
}
