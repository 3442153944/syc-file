package com.sunyuanling.filesync.api.file

/** 仅保留文件描述。候选节点和父链由 Rust 从已保存的配置生成。
 * 手动上传与快传由独立服务的 Rust 传输队列驱动 sys_core::upload，不再在 Kotlin 维护执行循环。
 */
object ChunkedUploader {
    const val DEFAULT_CHUNK_SIZE = 4 * 1024 * 1024
    data class Description(
        val totalSize: Long,
        val chunkSize: Int,
        val chunkCount: Int,
        val leafHashesHex: List<String>,
        val merkleRootHex: String,
        val fileHashHex: String
    )
}
