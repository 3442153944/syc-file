package sync

import (
	"os"

	"go.uber.org/zap"

	"syc-file/internal/model"
	"syc-file/pkg/logger"
	"syc-file/pkg/synccore"
)

func fileHashOnDisk(path string) (string, error) {
	return synccore.FileHash(path)
}

// ensureFileHash 为历史上从磁盘收编、尚未计算哈希的 trunk 记录补算哈希。
func (e *Engine) ensureFileHash(file *model.File) string {
	if file == nil || file.IsDirectory || file.FilePath == "" {
		return ""
	}
	if h := hashOf(*file); h != "" {
		return h
	}
	info, err := os.Stat(file.FilePath)
	if err != nil || info.IsDir() {
		logger.Logger.Warn("同步文件哈希补算跳过：文件不可用", zap.String("path", file.FilePath), zap.Error(err))
		return ""
	}
	h, err := fileHashOnDisk(file.FilePath)
	if err != nil {
		logger.Logger.Warn("同步文件哈希补算失败", zap.String("path", file.FilePath), zap.Error(err))
		return ""
	}
	file.FileHash = &h
	if file.ID > 0 {
		if err := e.db.Model(&model.File{}).
			Where("id = ? AND (file_hash IS NULL OR file_hash = '')", file.ID).
			Update("file_hash", h).Error; err != nil {
			logger.Logger.Warn("同步文件哈希回写失败", zap.Uint64("file_id", file.ID), zap.Error(err))
		}
	}
	return h
}
