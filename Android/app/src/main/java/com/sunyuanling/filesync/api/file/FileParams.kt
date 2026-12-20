// api/file/FileParams.kt
// 职责：文件模块所有请求参数数据类。
// 驼峰字段名，@SerialName 对应后端 snake_case 字段，来源于后端 Go struct json tag。
package com.sunyuanling.filesync.api.file

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

// ==================== 删除文件 ====================

/** 删除远端单个文件（由用户主动发起，拒绝目录）。 */
@Serializable
data class DeleteFileParams(
    /** 远端目录 */
    val path: String,
    /** 文件名 */
    val name: String
)

// ==================== 获取可用磁盘 ====================

@Serializable
data class AvailableDisksParams(
    /** 指定磁盘路径（可选，为空则返回所有磁盘列表） */
    @SerialName("disk_path")
    val diskPath: String = "",
    /** 是否返回详细信息（可选） */
    val detailed: Boolean = false
)

// ==================== 遍历目录 ====================

@Serializable
data class TraverseDirectoryParams(
    /** 目录路径（必填） */
    val path: String,
    /** 页码（选填，不传则返回全部） */
    val page: Int = 0,
    /** 每页数量（选填） */
    @SerialName("page_size")
    val pageSize: Int = 0
)

// ==================== 下载 ====================

/**
 * 下载请求参数。
 * 注意：/v1/file/download 是 GET 请求，参数以 query string 形式传递。
 * token 无法通过 header 携带，需拼入 URL query 参数。
 * 详见 FileApi.buildDownloadUrl()。
 */
data class DownloadParams(
    /** 文件路径（必填） */
    val path: String,
    /** 文件名（必填） */
    val name: String,
    /** 设备 ID（可选） */
    val deviceId: String = ""
)

// ==================== 下载历史 ====================

@Serializable
// 两个字段都必须编码。服务端缺少任意一个字段时会回传全部历史。
data class DownloadHistoryParams(
    val pageNum: Int,
    val pageSize: Int
)

@Serializable
/** 删除下载记录ids */
data class DeleteDownloadHistoryParams(
    /** 下载记录 ids 列表 */
    val ids: List<Int>
)
