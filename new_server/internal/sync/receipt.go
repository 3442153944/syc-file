package sync

import (
	"encoding/hex"
	"errors"
	"github.com/gin-gonic/gin"
	"gorm.io/gorm"
	"gorm.io/gorm/clause"
	"strconv"
	"syc-file/internal/model"
	"syc-file/pkg/token"
	"time"
)

// ConflictReceipt 仅允许来源设备补查离线期间遗漏的处理决定。
func (h *APIHandler) ConflictReceipt(c *gin.Context) {
	uid, ok := requireUser(c)
	if !ok {
		return
	}
	claims := c.MustGet("UserInfo").(*token.Claims)
	id, err := strconv.ParseUint(c.Param("id"), 10, 64)
	if err != nil || id == 0 || claims.DeviceID == "" || claims.DeviceID != c.GetHeader("Device-Id") {
		jsonErr(c, 400, "无效的设备或冲突编号")
		return
	}
	var record model.SyncConflict
	if h.engine.db.Where("user_id = ? AND device_id = ? AND id = ?", uid, claims.DeviceID, id).First(&record).Error != nil || record.DeviceID != claims.DeviceID {
		jsonErr(c, 404, "冲突记录不可用")
		return
	}
	jsonOK(c, record)
}

// ConflictApplied 接收源设备清理待处理副本后的回执。自动合并直接关闭待办，
// 人工处理只确认先前的选择。重复提交同一结果不重复派发下载任务。
func (h *APIHandler) ConflictApplied(c *gin.Context) {
	uid, ok := requireUser(c)
	if !ok {
		return
	}
	claims := c.MustGet("UserInfo").(*token.Claims)
	id, err := strconv.ParseUint(c.Param("id"), 10, 64)
	var req struct {
		Resolution string `json:"resolution"`
		Hash       string `json:"file_hash"`
	}
	if err != nil || id == 0 || claims.DeviceID == "" || claims.DeviceID != c.GetHeader("Device-Id") ||
		c.ShouldBindJSON(&req) != nil || len(req.Hash) != 64 {
		jsonErr(c, 400, "无效的设备或处理结果")
		return
	}
	if _, err := hex.DecodeString(req.Hash); err != nil {
		jsonErr(c, 400, "文件哈希无效")
		return
	}
	err = h.engine.db.Transaction(func(tx *gorm.DB) error {
		var record model.SyncConflict
		if err := tx.Clauses(clause.Locking{Strength: "UPDATE"}).Where("id = ? AND user_id = ? AND device_id = ?", id, uid, claims.DeviceID).First(&record).Error; err != nil || record.DeviceID != claims.DeviceID {
			return errors.New("设备不匹配")
		}
		if record.AppliedAt != nil {
			if derefStr(record.AppliedHash) == req.Hash && derefStr(record.Resolution) == req.Resolution {
				return nil
			}
			return errors.New("已有其他处理结果")
		}
		now := time.Now()
		updates := map[string]interface{}{"applied_hash": req.Hash, "applied_at": now}
		if record.Status == model.ConflictStatusPending && req.Resolution == model.ResolutionMerged {
			updates["status"] = model.ConflictStatusResolved
			updates["resolution"] = req.Resolution
			updates["resolved_at"] = now
		} else if record.Status != model.ConflictStatusResolved || derefStr(record.Resolution) != req.Resolution {
			return errors.New("处理方式与已有决定不符")
		}
		// 只有服务器已有对应内容才能确认，拒绝拿一个任意哈希关闭待办。
		var file model.File
		if err := tx.Where("id = ? AND user_id = ? AND is_deleted = ?", record.FileID, uid, false).First(&file).Error; err != nil || derefStr(file.FileHash) != req.Hash {
			return errors.New("文件版本不符")
		}
		return tx.Model(&record).Updates(updates).Error
	})
	if err != nil {
		jsonErr(c, 409, "冲突处理结果与当前版本不一致")
		return
	}
	jsonOK(c, nil)
}
