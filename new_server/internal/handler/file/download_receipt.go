package file

import (
	"encoding/hex"
	"encoding/json"
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"strconv"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/redis/go-redis/v9"
	"gorm.io/gorm"
	"syc-file/internal/model"
	"syc-file/internal/ws"
	"syc-file/pkg/response"
	"syc-file/pkg/synccore"
	"syc-file/pkg/token"
)

// 分片只负责读取。会话绑定登录设备、源文件版本和唯一历史行，不能由客户端指定记录 ID。
type downloadSession struct {
	ID       uint64
	Path     string
	Size     int64
	Modified int64
}

var receiptID = regexp.MustCompile("^[a-zA-Z0-9_-]{16,80}$")

const receiptTTL = 24 * time.Hour

func receiptKey(user *token.Claims, id string) string {
	return fmt.Sprintf("download:receipt:%d:%s:%s", user.UserID, user.DeviceID, id)
}

func serveReceiptRange(c *gin.Context, db *gorm.DB, cache *redis.Client, user *token.Claims, device uint, file *os.File, info os.FileInfo) {
	id := c.Query("session_id")
	if !receiptID.MatchString(id) || cache == nil {
		c.AbortWithStatus(400)
		return
	}
	key := receiptKey(user, id)
	ctx := c.Request.Context()
	raw, err := cache.Get(ctx, key).Bytes()
	var s downloadSession
	if err == redis.Nil && c.GetHeader("X-Download-Init") == "1" && c.GetHeader("Range") == "bytes=0-0" {
		// Android 串行探测后才发分片。重复探测复用同一行，并发初始化只有一个能创建。
		ok, err := cache.SetNX(ctx, key, "initializing", time.Minute).Result()
		if err != nil || !ok {
			c.AbortWithStatus(503)
			return
		}
		size, name, now := info.Size(), info.Name(), time.Now()
		row := model.DownloadHistory{UserID: uint(user.UserID), DeviceID: device, FileName: &name, FileSize: &size, StartedAt: &now, DownloadStatus: "pending"}
		ip := c.ClientIP()
		row.IPAddress = &ip
		if db.Create(&row).Error != nil {
			cache.Del(ctx, key)
			c.AbortWithStatus(500)
			return
		}
		s = downloadSession{row.ID, file.Name(), size, info.ModTime().UnixNano()}
		data, _ := json.Marshal(s)
		if cache.Set(ctx, key, data, receiptTTL).Err() != nil {
			c.AbortWithStatus(503)
			return
		}
	} else if err != nil || json.Unmarshal(raw, &s) != nil || s.Path != file.Name() || s.Size != info.Size() || s.Modified != info.ModTime().UnixNano() {
		c.AbortWithStatus(409)
		return
	}
	c.Header("X-History-ID", strconv.FormatUint(s.ID, 10))
	c.Header("Cache-Control", "private, no-store")
	c.Header("Content-Type", getMimeType(info.Name()))
	c.Header("Content-Disposition", "attachment")
	if s.Size == 0 {
		c.Header("Content-Range", "bytes */0")
		c.Status(416)
		return
	}
	http.ServeContent(c.Writer, c.Request, info.Name(), info.ModTime(), file)
}

func downloadReceipt(db *gorm.DB, cache *redis.Client) gin.HandlerFunc {
	return func(c *gin.Context) {
		value, _ := c.Get("UserInfo")
		user, ok := value.(*token.Claims)
		if !ok || user == nil {
			c.AbortWithStatus(401)
			return
		}
		var req struct {
			Session string `json:"session_id"`
			Event   string `json:"event"`
			Size    int64  `json:"size"`
			Hash    string `json:"hash"`
		}
		if cache == nil || c.ShouldBindJSON(&req) != nil || !receiptID.MatchString(req.Session) {
			c.AbortWithStatus(400)
			return
		}
		key := receiptKey(user, req.Session)
		ctx := c.Request.Context()
		raw, err := cache.Get(ctx, key).Bytes()
		var s downloadSession
		if err != nil || json.Unmarshal(raw, &s) != nil {
			c.AbortWithStatus(409)
			return
		}
		var row model.DownloadHistory
		if db.Where("id = ? AND user_id = ?", s.ID, user.UserID).First(&row).Error != nil {
			c.AbortWithStatus(404)
			return
		}
		if row.DownloadStatus == req.Event && (req.Event == "completed" || req.Event == "failed" || req.Event == "cancelled") {
			response.OK(c, nil)
			return
		}
		if row.DownloadStatus != "pending" {
			c.AbortWithStatus(409)
			return
		}
		switch req.Event {
		case "verify":
			if !checkFilePath(c, db, s.Path) {
				return
			}
			stat, err := os.Stat(s.Path)
			if err != nil || stat.Size() != s.Size || stat.ModTime().UnixNano() != s.Modified || req.Size != s.Size || len(req.Hash) != 64 {
				c.AbortWithStatus(409)
				return
			}
			hash, _, err := synccore.Finalize(s.Path, 4<<20, uint64(s.Size), nil, nil)
			if err != nil {
				c.AbortWithStatus(500)
				return
			}
			stat, err = os.Stat(s.Path)
			if err != nil || stat.Size() != s.Size || stat.ModTime().UnixNano() != s.Modified || hex.EncodeToString(hash) != req.Hash {
				c.AbortWithStatus(422)
				return
			}
			if cache.Set(ctx, key+":verified", req.Hash, receiptTTL).Err() != nil {
				c.AbortWithStatus(503)
				return
			}
			response.OK(c, nil)
			return
		case "completed":
			verified, err := cache.Get(ctx, key+":verified").Result()
			if err != nil || verified != req.Hash || req.Size != s.Size {
				c.AbortWithStatus(409)
				return
			}
		case "failed", "cancelled":
		default:
			c.AbortWithStatus(400)
			return
		}
		fields := map[string]any{"download_status": req.Event}
		if req.Event == "completed" {
			fields["completed_at"] = time.Now()
		}
		result := db.Model(&model.DownloadHistory{}).Where("id = ? AND user_id = ? AND download_status = ?", s.ID, user.UserID, "pending").Updates(fields)
		if result.Error != nil {
			c.AbortWithStatus(500)
			return
		}
		if result.RowsAffected == 1 {
			_ = ws.SendToUser(uint(user.UserID), ws.MessageType("file_download"), gin.H{"event": req.Event, "history_id": s.ID, "file_name": filepath.Base(s.Path), "file_size": s.Size})
		} else if db.First(&row, s.ID).Error != nil || row.DownloadStatus != req.Event {
			c.AbortWithStatus(409)
			return
		}
		response.OK(c, nil)
	}
}
