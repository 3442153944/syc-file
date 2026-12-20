package file

import (
	"errors"
	"net/http"

	"github.com/gin-gonic/gin"
	"gorm.io/gorm"

	"syc-file/internal/model"
	"syc-file/pkg/response"
	"syc-file/pkg/token"
)

var errShareSelectionChanged = errors.New("所选记录不存在或未过期，请刷新后重试")

// 仅删除生命周期清理完成的个人记录。有效链接即使已过到期时间，也必须先由清理任务回收。
func deleteExpiredShares(db *gorm.DB, owner uint, ids []uint64) error {
	if owner == 0 || len(ids) == 0 || len(ids) > 50 {
		return errShareSelectionChanged
	}
	return db.Transaction(func(tx *gorm.DB) error {
		result := tx.Where("user_id = ? AND status = ? AND id IN ?", owner, shareStatusExpired, ids).
			Delete(&model.ShareLink{})
		if result.Error != nil {
			return result.Error
		}
		// 混入他人记录、重复 ID 或状态变化时整批回滚，不暴露具体哪一条不属于本人。
		if result.RowsAffected != int64(len(ids)) {
			return errShareSelectionChanged
		}
		return nil
	})
}

func HandlerFuncDeleteExpiredShares(db *gorm.DB) gin.HandlerFunc {
	return func(c *gin.Context) {
		info, _ := c.Get("UserInfo")
		claims, ok := info.(*token.Claims)
		if !ok || claims == nil || claims.UserID <= 0 {
			response.WriteHTTP(c, http.StatusOK, 401, "请先登录", nil)
			return
		}
		var req struct {
			IDs []uint64 `json:"ids" binding:"required,min=1,max=50,dive,gt=0"`
		}
		if c.ShouldBindJSON(&req) != nil {
			response.WriteHTTP(c, http.StatusOK, 400, "请选择 1 至 50 条过期分享记录", nil)
			return
		}
		err := deleteExpiredShares(db.WithContext(c.Request.Context()), uint(claims.UserID), req.IDs)
		switch {
		case errors.Is(err, errShareSelectionChanged):
			response.WriteHTTP(c, http.StatusOK, 409, err.Error(), nil)
		case err != nil:
			response.WriteHTTP(c, http.StatusOK, 500, "删除分享记录失败", nil)
		default:
			response.WriteHTTP(c, http.StatusOK, 200, "ok", gin.H{"deleted": len(req.IDs)})
		}
	}
}
