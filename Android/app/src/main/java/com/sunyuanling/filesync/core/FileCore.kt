package com.sunyuanling.filesync.core

import android.util.Log

object FileCore {

    const val OK = 0
    const val ERR_IO = -1
    const val ERR_ARG = -2
    const val ERR_LEAF_MISMATCH = -3
    const val ERR_ROOT_MISMATCH = -4
    const val ERR_SIZE_MISMATCH = -5
    const val ERR_NOT_FOUND = -6
    const val ERR_ABANDONED = -7
    const val ERR_VERIFY = -8

    private const val TAG = "FileCore"

    /** 原生库是否可用（与 SyncCore 共用 libsync_core_jni.so）。 */
    val available: Boolean = try {
        System.loadLibrary("sync_core_jni")
        true
    } catch (t: Throwable) {
        Log.w(TAG, "file_core 原生库不可用: ${t.message}")
        false
    }

    private external fun nativePreallocate(path: String, totalSize: Long): Int
    external fun writeRange(path: String, offset: Long, data: ByteArray): Int
    private external fun nativeMove(src: String, dst: String): Int
    private external fun nativeEvict(path: String): Int

    /** 在目标位置创建/复用占位文件并预分配（断点续传不清空已有内容）。 */
    fun preallocate(path: String, totalSize: Long): Int =
        if (!available) ERR_IO
        else runCatching { nativePreallocate(path, totalSize) }.getOrDefault(ERR_IO)

    /** 原子发布（rename，跨卷退化为 copy + remove）。 */
    fun move(src: String, dst: String): Int =
        if (!available) ERR_IO
        else runCatching { nativeMove(src, dst) }.getOrDefault(ERR_IO)

    /** 逐出并关闭路径缓存句柄（删除/移动临时文件前调用）。 */
    fun evict(path: String): Int =
        if (!available) OK
        else runCatching { nativeEvict(path) }.getOrDefault(ERR_IO)

    fun describe(code: Int): String = when (code) {
        OK -> "ok"
        ERR_IO -> "IO 错误"
        ERR_ARG -> "参数错误"
        ERR_LEAF_MISMATCH -> "分片哈希不匹配"
        ERR_ROOT_MISMATCH -> "Merkle 根不匹配"
        ERR_SIZE_MISMATCH -> "大小不匹配"
        ERR_NOT_FOUND -> "文件不存在"
        ERR_ABANDONED -> "会话已放弃"
        ERR_VERIFY -> "校验失败"
        else -> "未知错误($code)"
    }
}
