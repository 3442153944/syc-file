package com.sunyuanling.filesync

import android.content.Intent
import androidx.test.platform.app.InstrumentationRegistry
import com.sunyuanling.filesync.core.DevicePairing
import com.sunyuanling.filesync.service.TransferService
import com.sunyuanling.filesync.util.UploadStaging
import org.json.JSONObject
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.io.File

/** 仅用于隔离包。外部测试程序收到首个分块后终止 UI PID，再放行 HTTP。 */
class UploadUiExitTest {
    private val ctx = InstrumentationRegistry.getInstrumentation().targetContext
    private val id = "ui-exit-test-19437"
    private fun command(op: String, input: JSONObject = JSONObject()): JSONObject {
        assumeTrue(ctx.packageName == "com.sunyuanling.filesync.runtime.meshtest")
        val reply = ctx.contentResolver.call(DevicePairing.uri(ctx), "transfer",
            input.put("op", op).put("id", id).toString(), null)
        val result = JSONObject(requireNotNull(reply?.getString("response")))
        check(!result.has("error")) { result.optString("error") }
        return result
    }

    private fun row(): JSONObject? {
        val list = command("transfer_list").getJSONArray("tasks")
        return (0 until list.length()).map { list.getJSONObject(it) }.firstOrNull { it.getString("id") == id }
    }

    @Test fun upload() {
        check(row() == null) { "请先检查并清理上次测试记录" }
        val root = File(ctx.noBackupFilesDir, "client_core/upload-selection")
        val file = UploadStaging.copy(root, "ui-exit.bin", ByteArray(8 shl 20) { it.toByte() }.inputStream())
        command("transfer_add", JSONObject().put("kind", "upload").put("name", file.name)
            .put("path",file.absolutePath).put("remote","fixture").put("total",file.length())
            .put("base","http://127.0.0.1:19437").put("device","runtime-probe")
            .put("token","loopback-only").put("account","exit-fixture"))
        ctx.startForegroundService(Intent(ctx, TransferService::class.java))
        repeat(900) {
            val state = requireNotNull(row())
            if (state.getString("state") == "completed") return
            check(state.getString("state") != "failed") { state.optString("error") }
            Thread.sleep(100)
        }
        error("测试服务未在时限内完成上传")
    }

    @Test fun verify() {
        val expected = InstrumentationRegistry.getArguments().getString("workerPid")?.toInt()
        if (expected != null) {
            check(command("transfer_status").getInt("daemon_pid") == expected) { "传输已切换至其他宿主" }
        }
        val task = requireNotNull(row())
        check(task.getString("state") == "completed") { task.optString("error") }
        check(task.getJSONObject("result").getLong("file_size") == (8L shl 20))
        command("transfer_remove")
    }

    @Test fun cleanup() {
        val task = row() ?: return
        if (task.getString("state") !in listOf("completed","failed","cancelled")) command("transfer_cancel")
        command("transfer_remove")
    }
}
