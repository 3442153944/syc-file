package com.sunyuanling.filesync.core

import android.content.Context
import android.os.SystemClock
import com.sunyuanling.filesync.api.user.LoginData
import com.sunyuanling.filesync.network.Request
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONObject
import android.net.Uri

/** 进程重启后仅保留账号和地址，签名密钥由 Rust 管理。 */
object DevicePairing {
    internal fun uri(context: Context) = Uri.parse("content://${context.packageName}.client_core")
    private val lock = Mutex()
    private data class Session(val base: String, val username: String, val token: String, val renewAt: Long)
    private var current: Session? = null
    private var retryAt = 0L
    private class Offline : Exception("服务器暂时不可达，请检查网络或证书")
    private var offline: Pair<String, String>? = null

    suspend fun waitingForNetwork(base: String, user: String) = lock.withLock {
        offline == (base to user)
    }

    sealed interface Result {
        data class Pending(val code: String) : Result
        data class SignedIn(val data: LoginData) : Result
    }

    internal suspend fun exchange(
        context: Context, base: String, username: String, device: String, enroll: Boolean, confirmed: String? = null
    ): Result = withContext(Dispatchers.IO) {
        val input = JSONObject()
            .put("base", base).put("username", username).put("device", device).put("pair", enroll).put("confirmed", confirmed)
        val reply = context.contentResolver.call(uri(context), "authenticate", input.toString(), null)
        val response = JSONObject(reply?.getString("response") ?: throw Offline())
        when (response.getInt("code")) {
            -2 -> throw Offline()
            202 -> Result.Pending(response.getJSONObject("data").getString("code"))
            200 -> Result.SignedIn(Request.json.decodeFromString<LoginData>(response.getJSONObject("data").toString()))
            else -> error(response.optString("message", "设备认证失败"))
        }
    }

    suspend fun submit(context: Context, base: String, username: String, confirmed: String?) =
        lock.withLock {
            exchange(context, base, username, Request.deviceId(), confirmed == null, confirmed)
        }

    suspend fun remember(base: String, username: String, token: String) = lock.withLock {
        current = Session(base, username, token, SystemClock.elapsedRealtime() + 25 * 60_000)
        offline = null
        retryAt = 0L
    }

    suspend fun clear() = lock.withLock {
        current = null
        offline = null
        retryAt = 0L
    }

    suspend fun token(context: Context, base: String, username: String): String? = lock.withLock {
        val now = SystemClock.elapsedRealtime()
        val previous = current?.takeIf { it.base == base && it.username == username }
        if (previous != null && now < previous.renewAt) return@withLock previous.token
        if (now < retryAt) return@withLock null
        try {
            offline = null
            val result = exchange(context, base, username, Request.deviceId(), false)
            val token = (result as Result.SignedIn).data.token
            current = Session(base, username, token, now + 25 * 60_000)
            token
        } catch (cancel: kotlinx.coroutines.CancellationException) {
            throw cancel
        } catch (e: Exception) {
            if (e is Offline) offline = base to username
            retryAt = now + 15_000
            null
        }
    }
}
