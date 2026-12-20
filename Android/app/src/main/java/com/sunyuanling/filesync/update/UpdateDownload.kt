package com.sunyuanling.filesync.update

import com.sunyuanling.filesync.api.update.AppReleaseDto
import com.sunyuanling.filesync.util.Blake3Util
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.nio.file.StandardCopyOption

/** 仅在应用私有缓存中写入，完整性检查通过后才原子发布 APK。 */
internal class UpdateDownload(private val client: OkHttpClient, private val dir: File) {
    fun fetch(
        release: AppReleaseDto,
        request: Request,
        progress: (Float?) -> Unit = {},
        verifying: () -> Unit = {}
    ): File {
        require(release.fileSize > 0) { "发布记录缺少安装包大小" }
        require(release.fileHash.matches(Regex("[a-fA-F0-9]{64}"))) { "发布记录缺少有效的安装包哈希" }
        check(dir.isDirectory || dir.mkdirs()) { "无法创建更新缓存" }
        val target = File(dir, "app_${release.versionCode}.apk")
        fun verify(file: File): Boolean {
            if (file.length() != release.fileSize) return false
            verifying()
            val hasher = Blake3Util.newHasher()
            file.inputStream().use { input ->
                val buffer = ByteArray(64 * 1024)
                while (true) {
                    val n = input.read(buffer)
                    if (n == -1) break
                    hasher.update(if (n == buffer.size) buffer else buffer.copyOf(n))
                }
            }
            return Blake3Util.toHex(hasher.digest()).equals(release.fileHash, true)
        }
        if (target.isFile && verify(target)) return target
        if (target.exists()) check(target.delete()) { "无法清理损坏的缓存" }
        val tmp = File.createTempFile("update-", ".part", dir)
        try {
            progress(null)
            client.newCall(request).execute().use { response ->
                if (response.code != 200) throw IOException("下载失败，HTTP ${response.code}")
                val body = response.body
                val type = body.contentType()
                require(type?.type != "text" && type?.subtype?.endsWith("json") != true) { "服务器未返回安装包" }
                val length = body.contentLength()
                require(length == -1L || length == release.fileSize) { "安装包大小与发布记录不一致" }
                val input = body.byteStream()
                tmp.outputStream().use { output ->
                    var written = 0L
                    val buffer = ByteArray(64 * 1024)
                    while (true) {
                        val n = input.read(buffer)
                        if (n == -1) break
                        written += n
                        require(written <= release.fileSize) { "安装包超出发布大小" }
                        output.write(buffer, 0, n)
                        progress(written.toFloat() / release.fileSize)
                    }
                }
            }
            check(verify(tmp)) { "安装包校验失败，请重试" }
            Files.move(tmp.toPath(), target.toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE)
            return target
        } finally {
            tmp.delete()
        }
    }
}
