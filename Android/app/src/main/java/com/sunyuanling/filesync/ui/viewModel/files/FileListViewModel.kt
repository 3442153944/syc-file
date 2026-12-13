// ui/viewModel/files/FileListViewModel.kt
package com.sunyuanling.filesync.ui.viewModel.files

import android.util.Log
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.sunyuanling.filesync.api.file.FileApi
import com.sunyuanling.filesync.api.file.TraverseDirectoryData
import com.sunyuanling.filesync.api.file.TraverseDirectoryParams
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.Job
import kotlinx.coroutines.isActive

class FileListViewModel : ViewModel() {

    private val _fileData = MutableStateFlow<TraverseDirectoryData?>(null)
    val fileData: StateFlow<TraverseDirectoryData?> = _fileData

    private val _loading = MutableStateFlow(false)
    val loading: StateFlow<Boolean> = _loading

    private val _error = MutableStateFlow<String?>(null)
    val error: StateFlow<String?> = _error

    private val _pathStack = MutableStateFlow<List<String>>(emptyList())
    val pathStack: StateFlow<List<String>> = _pathStack

    private var request: Job? = null

    fun loadDirectory(path: String) {
        request?.cancel()
        request = viewModelScope.launch {
            _loading.value = true
            _error.value = null

            try {
                FileApi.traverseDirectory(TraverseDirectoryParams(path))
                    .onSuccess { response ->
                        if (!isActive) return@onSuccess
                        if (response.code == 200 && response.data != null) {
                            _fileData.value = response.data
                            Log.d("FileListVM", "加载成功: ${response.data.totalCount} 项")
                        } else {
                            _error.value = response.message
                        }
                    }.onFailure { e ->
                        if (!isActive) return@onFailure
                        Log.e("FileListVM", "加载目录失败", e)
                        _error.value = e.message ?: "未知错误"
                    }
                _loading.value = false
            } catch (e: Exception) {
                if (!isActive) return@launch
                Log.e("FileListVM", "异常", e)
                _error.value = e.message ?: "未知错误"
                _loading.value = false
            }
        }
    }

    fun navigateTo(path: String) {
        // 保存当前路径到栈
        _fileData.value?.currentPath?.let { current ->
            _pathStack.value += current
        }
        loadDirectory(path)
    }

    fun navigateBack(): Boolean {
        val stack = _pathStack.value
        if (stack.isEmpty()) return false

        val previousPath = stack.last()
        _pathStack.value = stack.dropLast(1)
        loadDirectory(previousPath)
        return true
    }

    fun navigateToParent() {
        _fileData.value?.parentPath?.let { parent ->
            if (parent.isNotEmpty()) {
                if (_pathStack.value.isNotEmpty()) _pathStack.value = _pathStack.value.dropLast(1)
                loadDirectory(parent)
            }
        }
    }

    fun refresh() {
        _fileData.value?.currentPath?.let { loadDirectory(it) }
    }
    fun clearState() {
        request?.cancel()
        _fileData.value = null
        _pathStack.value = emptyList()
        _error.value = null
        _loading.value = false
    }
}

