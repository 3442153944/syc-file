// api/file/FileApi.kt
// 职责：文件相关 API 调用封装。
// 每个函数只做：组装参数 + 调用 Request.xSuspend，不包含业务逻辑。
// buildDownloadUrl() 是例外：token 无法通过 header 携带，故拼入 query string。
package com.sunyuanling.filesync.api.file

import com.sunyuanling.filesync.AppConfig
import com.sunyuanling.filesync.api.ApiRoutes
import com.sunyuanling.filesync.network.Request
import com.sunyuanling.filesync.network.Response as ApiResponse
import java.net.URLEncoder

object FileApi {

    suspend fun uploadSpace(): Result<ApiResponse<UploadSpace>> =
        Request.getSuspend<ApiResponse<UploadSpace>>("/storage/space")

    /**
     * 获取可用磁盘列表。
     */
    suspend fun getAvailableDisks(params: AvailableDisksParams = AvailableDisksParams()): Result<ApiResponse<AvailableDisksData>> {
        return Request.postSuspend<ApiResponse<AvailableDisksData>, AvailableDisksParams>(
            ApiRoutes.FILE_AVAILABLE_DISKS, params
        )
    }

    /**
     * 遍历目录。
     */
    suspend fun traverseDirectory(params: TraverseDirectoryParams): Result<ApiResponse<TraverseDirectoryData>> {
        return Request.postSuspend<ApiResponse<TraverseDirectoryData>, TraverseDirectoryParams>(
            ApiRoutes.FILE_TRAVERSE_DIRECTORY, params
        )
    }

    // ==================== 下载 ====================

    /**
     * 构建图片缩略图 URL（GET /file/thumbnail），token 同样拼入 query（交给 Coil 加载时无法带 header 以外的鉴权）。
     * @param width 长边上限，服务端只认 128 / 256 / 512，其它值归到最近一档
     * @param version 缓存版本号，调用方传文件大小即可：文件内容变了 URL 就变，客户端缓存自然失效。
     *                缩略图响应带 1 天的缓存期，不带版本号的话，文件刚被改动的一天内会一直看到旧图
     */
    suspend fun buildThumbnailUrl(path: String, name: String, width: Int = 256, version: Long = 0): String {
        val base = "${AppConfig.getBaseUrl()}/v1${ApiRoutes.FILE_THUMBNAIL}"
        val queryMap = linkedMapOf("path" to path, "name" to name, "w" to width.toString())
        if (version > 0) queryMap["v"] = version.toString()
        // 服务端鉴权同时校验 token 绑定的设备；Coil 无法带自定义头，只能把本机 device_id 放 query
        Request.deviceId().takeIf { it.isNotEmpty() }?.let { queryMap["device_id"] = it }
        Request.getToken()?.takeIf { it.isNotEmpty() }?.let { queryMap["token"] = it }
        return "$base?" + queryMap.entries.joinToString("&") { (k, v) -> "$k=${URLEncoder.encode(v, "UTF-8")}" }
    }

    /** 图片、视频预览和外部媒体加载器使用带设备绑定的临时 URL。手动下载由 Rust 队列执行。 */
    suspend fun buildDownloadUrl(params: DownloadParams, preview: Boolean = false): String {
        val base = "${AppConfig.getBaseUrl()}/v1${ApiRoutes.FILE_DOWNLOAD}"
        val token = Request.getToken()
        val localDeviceId = Request.deviceId()
        val queryMap = linkedMapOf<String, String>()
        queryMap["path"] = params.path
        if (preview) queryMap["preview"] = "1"
        queryMap["name"] = params.name
        if (localDeviceId.isNotEmpty()) {
            // 鉴权字段，必须是本机设备号
            queryMap["device_id"] = localDeviceId
        }
        if (params.deviceId.isNotEmpty() && params.deviceId != localDeviceId) {
            // 远端来源设备只用于下载历史归属，不能覆盖鉴权用的 device_id
            queryMap["source_device_id"] = params.deviceId
        }
        if (!token.isNullOrEmpty()) {
            queryMap["token"] = token
        }
        val queryString = queryMap.entries.joinToString("&") { (k, v) ->
            "$k=${URLEncoder.encode(v, "UTF-8")}"
        }
        return "$base?$queryString"
    }

    // ==================== 删除文件 ====================

    /**
     * 删除远端单个文件（拒绝目录）。
     * 供用户明确删除文件使用；同步上传不能先删除旧内容。
     * 文件不存在（404）对调用方视为可忽略的失败。
     */
    suspend fun deleteFile(params: DeleteFileParams): Result<ApiResponse<Unit?>> {
        return Request.postSuspend<ApiResponse<Unit?>, DeleteFileParams>(
            ApiRoutes.FILE_DELETE, params
        )
    }

    // ==================== 下载历史 ====================

    /**
     * 获取下载历史记录（分页）。
     */
    suspend fun getDownloadHistory(params: DownloadHistoryParams): Result<ApiResponse<DownloadHistoryData>> {
        return Request.postSuspend<ApiResponse<DownloadHistoryData>, DownloadHistoryParams>(
            ApiRoutes.FILE_DOWNLOAD_HISTORY, params
        )
    }

    /**
     * 删除下载记录ids
     * */
    suspend fun deleteDownloadHistory(parms: DeleteDownloadHistoryParams): Result<ApiResponse<DeleteDownloadHistoryResponse>> {
        return Request.postSuspend<ApiResponse<DeleteDownloadHistoryResponse>, DeleteDownloadHistoryParams>(
            ApiRoutes.FILE_DELETE_DOWNLOAD_HISTORY,
            parms
        )
    }
}
