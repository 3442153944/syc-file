// ui/components/files/FileItemCard.kt
package com.sunyuanling.filesync.ui.components.files

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.InsertDriveFile
import androidx.compose.material.icons.automirrored.filled.TextSnippet
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.sunyuanling.filesync.api.file.FileItem
import com.sunyuanling.filesync.ui.components.preview.FileThumbnail
import com.sunyuanling.filesync.ui.theme.AppTheme

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun FileItemCard(
    item: FileItem,
    onClick: () -> Unit,
    onLongClick: (() -> Unit)? = null,
    selectionMode: Boolean = false,
    selected: Boolean = false,
    modifier: Modifier = Modifier
) {
    Card(
        modifier = modifier
            .fillMaxWidth()
            .combinedClickable(
                onClick = onClick,
                onLongClick = onLongClick
            ),
        colors = if (selected) {
            CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.secondaryContainer)
        } else {
            CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow)
        },
        border = if (selected) null else BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
        elevation = CardDefaults.cardElevation(defaultElevation = 0.dp)
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            // 图片显示缩略图（本机已有就用本地的，否则取服务端几 KB 的缩略图），其余文件显示类型图标
            FileThumbnail(
                path = if (item.isDir) "" else item.path,
                name = item.name,
                size = item.size,
                thumbSize = 40.dp
            ) {
                Icon(
                    imageVector = getFileIcon(item),
                    contentDescription = null,
                    tint = getFileIconColor(item),
                    modifier = Modifier.size(32.dp)
                )
            }

            // 文件信息
            Column(
                modifier = Modifier.weight(1f)
            ) {
                Text(
                    text = item.name,
                    style = MaterialTheme.typography.bodyLarge,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
                Row(
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    if (item.isDir) {
                        if (item.childrenCount > 0) {
                            Text(
                                text = "${item.childrenCount} 项",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                        }
                    } else {
                        Text(
                            text = formatSize(item.size),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                    Text(
                        text = formatModTime(item.modTime),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
            }

            // 多选模式显示勾选框；否则箭头（文件夹）/下载图标（文件）
            when {
                selectionMode -> {
                    Checkbox(checked = selected, onCheckedChange = null)
                }
                item.isDir -> {
                    Icon(
                        imageVector = Icons.Default.ChevronRight,
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
                else -> {
                    Icon(
                        imageVector = Icons.Default.Download,
                        contentDescription = "下载",
                        tint = MaterialTheme.colorScheme.primary,
                        modifier = Modifier.size(20.dp)
                    )
                }
            }
        }
    }
}

fun getFileIcon(item: FileItem): ImageVector {
    if (item.isDir) return Icons.Default.Folder

    return when (item.extension.lowercase()) {
        ".jpg", ".jpeg", ".png", ".gif", ".webp", ".bmp" -> Icons.Default.Image
        ".mp4", ".avi", ".mkv", ".mov", ".wmv" -> Icons.Default.VideoFile
        ".mp3", ".wav", ".flac", ".aac", ".ogg" -> Icons.Default.AudioFile
        ".pdf" -> Icons.Default.PictureAsPdf
        ".doc", ".docx" -> Icons.Default.Description
        ".xls", ".xlsx" -> Icons.Default.TableChart
        ".ppt", ".pptx" -> Icons.Default.Slideshow
        ".zip", ".rar", ".7z", ".tar", ".gz" -> Icons.Default.FolderZip
        ".txt", ".md", ".log" -> Icons.AutoMirrored.Filled.TextSnippet
        ".html", ".htm", ".css", ".js", ".ts" -> Icons.Default.Code
        ".json", ".xml", ".yaml", ".yml" -> Icons.Default.DataObject
        ".py", ".java", ".kt", ".c", ".cpp", ".go", ".rs" -> Icons.Default.Code
        ".php" -> Icons.Default.Code
        ".exe", ".msi", ".apk" -> Icons.Default.InstallDesktop
        else -> Icons.AutoMirrored.Filled.InsertDriveFile
    }
}

@Composable
fun getFileIconColor(item: FileItem): Color {
    // 文件类型色属于内容标识色，统一走 AppTheme，避免散落 HEX
    return AppTheme.colors.fileTypes.colorFor(item.isDir, item.extension)
}

fun formatModTime(isoTime: String): String {
    // 简单处理：取日期部分
    return try {
        isoTime.take(10)
    } catch (_: Exception) {
        ""
    }
}