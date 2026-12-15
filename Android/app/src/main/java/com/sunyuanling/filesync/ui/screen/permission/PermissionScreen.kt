// ui/screen/permission/PermissionScreen.kt
package com.sunyuanling.filesync.ui.screen.permission

import androidx.compose.foundation.layout.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.sunyuanling.filesync.util.PermissionHelper
import com.sunyuanling.filesync.util.rememberPermissionState

/**
 * 权限申请页面
 */
@Composable
fun PermissionScreen(
    onPermissionsGranted: () -> Unit
) {
    val context = LocalContext.current

    var initialCheck by remember { mutableStateOf<PermissionCheckResult?>(null) }
    LaunchedEffect(context) {
        initialCheck = PermissionCheckResult(
            PermissionHelper.hasAllPermissions(context),
            PermissionHelper.hasManageExternalStoragePermission()
        )
    }
    val check = initialCheck ?: return
    val permissionState = rememberPermissionState(
        initialBasicPermissions = check.hasBasicPermissions,
        initialManageStorage = check.hasManageStorage
    )

    // 自动检查是否所有权限都已授予
    LaunchedEffect(permissionState.permissionsGranted, permissionState.manageStorageGranted) {
        if (permissionState.permissionsGranted &&
            permissionState.manageStorageGranted) {
            onPermissionsGranted()
        }
    }

    Box(
        modifier = Modifier.fillMaxSize(),
        contentAlignment = Alignment.Center
    ) {
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(16.dp),
            modifier = Modifier.padding(32.dp)
        ) {
            Icon(
                imageVector = Icons.Default.Security,
                contentDescription = null,
                modifier = Modifier.size(64.dp),
                tint = MaterialTheme.colorScheme.primary
            )

            Text(
                "权限申请",
                fontSize = 24.sp,
                style = MaterialTheme.typography.headlineMedium
            )

            Text(
                "应用需要以下权限才能正常运行",
                fontSize = 14.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )

            Spacer(modifier = Modifier.height(8.dp))

            if (!permissionState.permissionsGranted) {
                PermissionCard(
                    title = "基础权限",
                    description = "存储、通讯录、短信、摄像头、麦克风",
                    isGranted = false,
                    onRequest = { permissionState.requestPermissions() }
                )
            }

            if (!permissionState.manageStorageGranted) {
                PermissionCard(
                    title = "文件管理权限",
                    description = "访问所有文件和文件夹",
                    isGranted = false,
                    onRequest = { permissionState.requestManageStorage() }
                )
            }

            if (permissionState.permissionsGranted &&
                permissionState.manageStorageGranted) {
                Spacer(modifier = Modifier.height(8.dp))
                Text(
                    "✓ 所有权限已授予，正在进入应用...",
                    fontSize = 16.sp,
                    color = MaterialTheme.colorScheme.primary
                )
            }
        }
    }
}

@Composable
private fun PermissionCard(
    title: String,
    description: String,
    isGranted: Boolean,
    onRequest: () -> Unit
) {
    ElevatedCard(
        modifier = Modifier.fillMaxWidth()
    ) {
        Column(
            modifier = Modifier.padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                Icon(
                    imageVector = if (isGranted) Icons.Default.CheckCircle else Icons.Default.Info,
                    contentDescription = null,
                    tint = if (isGranted)
                        MaterialTheme.colorScheme.primary
                    else
                        MaterialTheme.colorScheme.onSurfaceVariant
                )
                Text(
                    text = title,
                    style = MaterialTheme.typography.titleMedium
                )
            }

            Text(
                text = description,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )

            if (!isGranted) {
                Button(
                    onClick = onRequest,
                    modifier = Modifier.fillMaxWidth()
                ) {
                    Text("授予权限")
                }
            }
        }
    }
}

data class PermissionCheckResult(
    val hasBasicPermissions: Boolean,
    val hasManageStorage: Boolean
)