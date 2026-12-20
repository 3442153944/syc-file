package com.sunyuanling.filesync.util

import android.util.Log
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.DataOutputStream
import java.io.File

object RootHelper {

    // 检查设备是否已Root
    suspend fun isDeviceRooted(): Boolean = withContext(Dispatchers.IO) {
        val paths = arrayOf(
            "/system/app/Superuser.apk",
            "/sbin/su",
            "/system/bin/su",
            "/system/xbin/su",
            "/data/local/xbin/su",
            "/data/local/bin/su",
            "/system/sd/xbin/su",
            "/system/bin/failsafe/su",
            "/data/local/su",
            "/su/bin/su"
        )

        try {
            paths.any { File(it).exists() }
        } catch (e: SecurityException) {
            false
        } catch (e: Exception) {
            false
        }
    }

    /** 只用于需要实际权限的安装和网络操作。是否弹出授权提示由设备的管理器决定。 */
    suspend fun checkRootAccess(): Boolean = withContext(Dispatchers.IO) {
        runCatching {
            val process = ProcessBuilder("su", "-c", "id -u").redirectErrorStream(true).start()
            try {
                process.outputStream.close()
                process.waitFor(12, java.util.concurrent.TimeUnit.SECONDS) &&
                    process.exitValue() == 0 &&
                    process.inputStream.bufferedReader().use { it.readText().trim() == "0" }
            } finally {
                if (process.isAlive) process.destroy()
            }
        }.getOrDefault(false)
    }

    /**
     * 执行Root命令
     */
    suspend fun executeRootCommand(command: String): Result<String> = withContext(Dispatchers.IO) {
        try {
            val process = Runtime.getRuntime().exec("su")
            val os = DataOutputStream(process.outputStream)

            os.writeBytes("$command\n")
            os.writeBytes("exit\n")
            os.flush()
            os.close()

            val output = process.inputStream.bufferedReader().readText()
            val error = process.errorStream.bufferedReader().readText()

            process.waitFor()

            if (process.exitValue() == 0) {
                Result.success(output)
            } else {
                Result.failure(Exception(error.ifEmpty { "Command failed with exit code ${process.exitValue()}" }))
            }
        } catch (e: Exception) {
            Result.failure(e)
        }
    }

    /**
     * 列出指定路径下的所有目录
     */
    suspend fun listDirectories(path: String): List<File> = withContext(Dispatchers.IO) {
        try {
            // 转义路径中的特殊字符
            val escapedPath = path.replace("\"", "\\\"")

            // 使用 find 命令查找所有目录（只查找一级子目录）
            val command = "su -c \"find \\\"$escapedPath\\\" -maxdepth 1 -mindepth 1 -type d\""
            val process = Runtime.getRuntime().exec(arrayOf("sh", "-c", command))

            val output = process.inputStream.bufferedReader().readText()
            val error = process.errorStream.bufferedReader().readText()

            process.waitFor()

            if (process.exitValue() == 0 && output.isNotBlank()) {
                output.lines()
                    .mapNotNull { line ->
                        val trimmed = line.trim()
                        if (trimmed.isNotBlank()) {
                            File(trimmed)
                        } else {
                            null
                        }
                    }
                    .sortedBy { it.name.lowercase() }
            } else {
                if (error.isNotBlank()) {
                    Log.e("RootHelper", "列出目录失败: $error")
                }
                emptyList()
            }
        } catch (e: Exception) {
            Log.e("RootHelper", "列出目录异常", e)
            emptyList()
        }
    }
}
