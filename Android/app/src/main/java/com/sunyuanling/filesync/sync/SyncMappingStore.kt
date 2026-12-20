package com.sunyuanling.filesync.sync

import com.sunyuanling.filesync.core.BackendState
import org.json.JSONObject
import android.os.Environment
import android.util.Log
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import java.io.File

/** 一条设备本地映射。 */
@Serializable
data class SyncMapping(
    @SerialName("folder_id") val folderId: Long,
    /** 本地根目录绝对路径 */
    @SerialName("local_path") val localPath: String,
    /** 本机是否启用该文件夹的同步 */
    val enabled: Boolean = true,
)

object SyncMappingStore {

    private const val TAG = "SyncMappingStore"

    private val json = Json { ignoreUnknownKeys = true; prettyPrint = true }

    private val _mappings = MutableStateFlow<Map<Long, SyncMapping>>(emptyMap())
    val mappings: StateFlow<Map<Long, SyncMapping>> = _mappings.asStateFlow()

    fun load() {
        runCatching {
            val rows = BackendState.call("settings").getJSONArray("mappings")
            val list = json.decodeFromString<List<SyncMapping>>(rows.toString())
            _mappings.value = list.associateBy { it.folderId }
        }.onFailure { Log.w(TAG, "读取映射失败",it) }
    }

    fun mappingFor(folderId: Long): SyncMapping? = _mappings.value[folderId]

    /** 已启用且本地目录非空的映射。 */
    fun enabledMappingFor(folderId: Long): SyncMapping? =
        _mappings.value[folderId]?.takeIf { it.enabled && it.localPath.isNotEmpty() }

    fun put(mapping: SyncMapping) {
        BackendState.call("map", JSONObject().put("id",mapping.folderId)
            .put("mapping",JSONObject(json.encodeToString(mapping)).put("enabled",mapping.enabled)))
        load()
    }

    fun remove(folderId: Long) {
        BackendState.call("map", JSONObject().put("id",folderId))
        load()
    }

    /** 建议的默认本地路径：<ExternalStorage>/FileSync/sync/<文件夹名>。 */
    fun defaultLocalPath(folderName: String, folderId: Long): String {
        val safe = folderName.ifBlank { "folder_$folderId" }
            .replace(Regex("""[\\/:*?"<>|]"""), "_")
        return File(Environment.getExternalStorageDirectory(), "FileSync/sync/$safe").absolutePath
    }
}
