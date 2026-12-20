package update

import (
	"errors"
	"os"
	"path/filepath"
	"strconv"
	"strings"

	"github.com/gin-gonic/gin"
	"gorm.io/gorm"
	"syc-file/config"
	"syc-file/internal/model"
)

// 桌面发布采用稳定 x.y.z，与安卓现有整数版本约定兼容。
func desktopVersionCode(version string) (int64, error) {
	parts := strings.Split(version, ".")
	if len(parts) != 3 {
		return 0, errors.New("版本名应为 x.y.z（如 0.1.1）")
	}
	var v [3]int64
	for i, part := range parts {
		if part == "" || (len(part) > 1 && part[0] == '0') {
			return 0, errors.New("版本名格式无效")
		}
		for _, c := range part {
			if c < '0' || c > '9' {
				return 0, errors.New("仅支持稳定版本 x.y.z")
			}
		}
		n, err := strconv.ParseInt(part, 10, 64)
		if err != nil || n < 0 || (i > 0 && n > 99) || n > 900000000000000 {
			return 0, errors.New("版本号超出范围（次版本和修订号应小于100）")
		}
		v[i] = n
	}
	return v[0]*10000 + v[1]*100 + v[2], nil
}

func validateTarget(platform, arch, bundle, version, name string) (int64, error) {
	if platform == "android" {
		if arch != "" || bundle != "" {
			return 0, errors.New("Android 无需选择桌面架构或包类型")
		}
		return 0, nil // 保持安卓历史版本号/版本名行为。
	}
	if platform != "windows" && platform != "linux" {
		return 0, errors.New("不支持的平台")
	}
	if arch != "x86_64" && arch != "aarch64" && arch != "i686" {
		return 0, errors.New("请选择安装包的目标架构")
	}
	ext := map[string]string{"slint-nsis": ".exe", "slint-deb": ".deb"}[bundle]
	if ext == "" || (platform == "windows" && bundle != "slint-nsis") || (platform == "linux" && bundle != "slint-deb") {
		return 0, errors.New("平台与安装包类型不匹配")
	}
	if strings.ContainsAny(name, "/\\") || !strings.HasSuffix(strings.ToLower(name), ext) {
		return 0, errors.New("安装包扩展名与包类型不匹配")
	}
	return desktopVersionCode(version)
}

// 不迁移或删除旧记录。客户端查询、版本管理和包下载共用同一目标范围。
func supportedReleases(db *gorm.DB) *gorm.DB {
	return db.Where("(platform = ? OR (platform = ? AND bundle_type = ?) OR (platform = ? AND bundle_type = ?))",
		"android", "windows", "slint-nsis", "linux", "slint-deb")
}

func releaseQuery(db *gorm.DB, platform, arch, bundle string) *gorm.DB {
	q := supportedReleases(db).Where("platform = ?", platform)
	if platform != "android" {
		q = q.Where("arch = ? AND bundle_type = ?", arch, bundle)
	}
	return q
}

func (h *APIHandler) DownloadPackage(c *gin.Context) {
	if _, ok := requireUser(c); !ok {
		return
	}
	var rel model.AppRelease
	if err := supportedReleases(h.db).Where("id = ? AND enabled = ?", c.Param("id"), true).First(&rel).Error; err != nil {
		c.Status(404)
		return
	}
	real, err := filepath.EvalSymlinks(rel.FilePath)
	if err != nil || !config.Live().IsPathAllowed(real) {
		c.Status(404)
		return
	}
	info, err := os.Stat(real)
	if err != nil || !info.Mode().IsRegular() {
		c.Status(404)
		return
	}
	c.FileAttachment(real, rel.FileName)
}
