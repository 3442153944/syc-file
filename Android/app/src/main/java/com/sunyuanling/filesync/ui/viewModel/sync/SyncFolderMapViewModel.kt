// ui/viewModel/sync/SyncFolderMapViewModel.kt
// 职责：同步文件夹映射页数据源——服务器唯一 folder（Windows 端创建）+ 本设备映射。
package com.sunyuanling.filesync.ui.viewModel.sync

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.sunyuanling.filesync.api.sync.SyncApi
import com.sunyuanling.filesync.api.sync.SyncFolderInfo
import com.sunyuanling.filesync.sync.SyncEngine
import com.sunyuanling.filesync.sync.SyncMapping
import com.sunyuanling.filesync.sync.SyncMappingStore
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import java.io.File

data class FolderMapUiState(
    val loading: Boolean = false,
    val error: String? = null,
    val folder: SyncFolderInfo? = null,
)

class SyncFolderMapViewModel : ViewModel() {

    private val _uiState = MutableStateFlow(FolderMapUiState())
    val uiState: StateFlow<FolderMapUiState> = _uiState.asStateFlow()

    /** 本设备映射（folderId → SyncMapping），直接暴露 Store 的流。 */
    val mappings = SyncMappingStore.mappings

    init {
        SyncMappingStore.load()
    }

    fun refresh() {
        if (_uiState.value.loading) return
        _uiState.value = _uiState.value.copy(loading = true, error = null)
        viewModelScope.launch {
            SyncApi.getFolder()
                .onSuccess { resp ->
                    _uiState.value = _uiState.value.copy(loading = false, folder = resp.data)
                }
                .onFailure { e ->
                    _uiState.value = _uiState.value.copy(loading = false, error = e.message ?: "无法获取远端目录", folder = null)
                }
        }
    }

    /** 本地提交不依赖远端请求。基线标识由后台根据实际路径决定，启停时保留原标识。 */
    fun setMapping(folderId: Long, localPath: String, enabled: Boolean): Boolean = applyChange {
        val dir = File(localPath)
        require(dir.isAbsolute && dir.parent != null && ".." !in localPath.split('/'))
        if (enabled) dir.mkdirs()
        SyncMappingStore.put(SyncMapping(folderId = folderId, localPath = localPath, enabled = enabled))
    }

    /** 解除本机绑定并通知引擎刷新，不删除磁盘文件。 */
    fun removeMapping(folderId: Long) = applyChange {
        SyncMappingStore.remove(folderId)
    }

    private fun applyChange(change: () -> Unit): Boolean {
        return runCatching {
            change()
            SyncEngine.onMappingsChanged()
        }.onFailure {
            _uiState.value = _uiState.value.copy(error = "本机映射保存失败，请检查目录和后台服务")
        }.isSuccess
    }

    fun defaultPathFor(folder: SyncFolderInfo): String =
        SyncMappingStore.defaultLocalPath(folder.name, folder.id)

    /** 按默认路径映射并启用（未映射提示弹窗的"一键映射"）。 */
    fun mapDefault(folder: SyncFolderInfo) {
        setMapping(folder.id, defaultPathFor(folder), enabled = true)
    }
}
