package file

import (
	"bytes"
	"context"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"strconv"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/redis/go-redis/v9"
	"go.uber.org/zap"
	"gorm.io/gorm"

	"syc-file/internal/sync"
	"syc-file/pkg/logger"
	"syc-file/pkg/response"
	"syc-file/pkg/synccore"
	"syc-file/pkg/token"
	"syc-file/pkg/upload_store"
)

// 上传协议 v2（流式）的 Go 侧编排：
//   - Rust 流式接收器按字节区间收片，Go 只做鉴权/会话/低频 Redis 快照；
//   - init/chunk/status/complete 走本文件的辅助函数；
//   - complete 的整文件哈希校验失败时，客户端按块发期望哈希（/upload/verify），
//     Go 逐块比对、丢弃坏区间，客户端只重传这些区间。

// 修复流程的单次块数与块大小范围（一次 verify 请求最多 4096*32B = 128KiB 哈希）。
const (
	verifyBlockMin = 64 << 10
	verifyBlockMax = 16 << 20
	verifyHashPage = 4096
)

// maxStreamPart 单次 chunk 请求体上限。客户端段长最大 8MiB，这里留足余量并挡异常输入。
const maxStreamPart = 16 << 20

// ensureStreamReceiver 确保流式接收器在线；不在线时从 Redis 的区间快照恢复。
func ensureStreamReceiver(ctx context.Context, sess *upload_store.Session) error {
	if synccore.StreamExists(sess.ID) {
		return nil
	}
	intervals, _, err := upload_store.Global.StreamState(ctx, sess.ID)
	if err != nil {
		return err
	}
	_, err = synccore.StreamOpen(sess.ID, sess.TempPath, uint64(sess.TotalSize), intervals, uploadSessionTTL)
	return err
}

// persistStreamSnapshot 把已接收区间写入 Redis（低频），成功后 ack 清 dirty。
// 失败只记 warn：数据仍在 Rust/磁盘上，不影响正确性。
func persistStreamSnapshot(ctx context.Context, uploadID string) {
	intervals, err := synccore.StreamIntervalsJSON(uploadID)
	if err != nil {
		logger.Logger.Warn("导出流式接收区间失败", zap.String("upload_id", uploadID), zap.Error(err))
		return
	}
	received, err := synccore.StreamReceived(uploadID)
	if err != nil {
		logger.Logger.Warn("读取流式接收进度失败", zap.String("upload_id", uploadID), zap.Error(err))
		return
	}
	if err := upload_store.Global.PersistStreamState(ctx, uploadID, intervals, int64(received), uploadSessionTTL); err != nil {
		logger.Logger.Warn("持久化流式接收区间失败", zap.String("upload_id", uploadID), zap.Error(err))
		return
	}
	if err := synccore.StreamSnapshotAck(uploadID); err != nil {
		logger.Logger.Warn("确认流式区间快照失败", zap.String("upload_id", uploadID), zap.Error(err))
	}
}

// streamProgress 返回已接收字节数与缺失区间 JSON（接收器不在线时先按 Redis 快照恢复）。
func streamProgress(ctx context.Context, sess *upload_store.Session) (int64, string, error) {
	if err := ensureStreamReceiver(ctx, sess); err != nil {
		return 0, "", err
	}
	received, err := synccore.StreamReceived(sess.ID)
	if err != nil {
		return 0, "", err
	}
	missing, err := synccore.StreamMissingJSON(sess.ID)
	if err != nil {
		return 0, "", err
	}
	return int64(received), missing, nil
}

// uploadVerifyReq 一次修复校验的分页请求。
type uploadVerifyReq struct {
	UploadID   string `json:"upload_id"`
	BlockSize  int64  `json:"block_size"`
	StartBlock int64  `json:"start_block"`
	// Hashes 为连续 N 个块的期望 blake3（N*32 字节，hex）。
	Hashes string `json:"hashes"`
}

// handleStreamWrite 收一段任意偏移的字节（v2）。不需要 Go 侧全局锁：Rust 接收器内部
// 串行化写与 finalize，重复写同样的字节幂等；多链路并发段可以直接并行落盘。
func handleStreamWrite(c *gin.Context, ctx context.Context, sess *upload_store.Session) {
	offsetText := firstNonEmpty(c.Query("offset"), c.GetHeader("Upload-Offset"))
	offset, err := strconv.ParseUint(offsetText, 10, 64)
	if offsetText == "" || err != nil {
		response.WriteHTTP(c, http.StatusOK, 400, "缺少或非法 offset", nil)
		return
	}
	c.Request.Body = http.MaxBytesReader(c.Writer, c.Request.Body, maxStreamPart)
	data, rerr := io.ReadAll(c.Request.Body)
	if rerr != nil {
		response.WriteHTTP(c, http.StatusOK, 400, "片段过大或读取失败", nil)
		return
	}
	if len(data) == 0 {
		response.WriteHTTP(c, http.StatusOK, 400, "空片段", nil)
		return
	}
	total := uint64(sess.TotalSize)
	if offset > total || uint64(len(data)) > total-offset {
		response.WriteHTTP(c, http.StatusOK, 400, "偏移越界", nil)
		return
	}
	if err := ensureStreamReceiver(ctx, sess); err != nil {
		logger.Logger.Error("初始化流式接收器失败", zap.String("upload_id", sess.ID), zap.Error(err))
		response.WriteHTTP(c, http.StatusOK, 500, "接收失败", nil)
		return
	}
	tWrite := time.Now()
	res, werr := synccore.StreamWrite(sess.ID, offset, data)
	writeDur := time.Since(tWrite)
	if werr != nil {
		switch {
		case errors.Is(werr, synccore.ErrArg):
			response.WriteHTTP(c, http.StatusOK, 400, "片段参数无效", nil)
		case errors.Is(werr, synccore.ErrReceiverNotFound):
			response.WriteHTTP(c, http.StatusOK, 500, "接收器缺失", nil)
		default:
			logger.Logger.Error("流式写盘失败", zap.String("upload_id", sess.ID), zap.Uint64("offset", offset), zap.Error(werr))
			response.WriteHTTP(c, http.StatusOK, 500, "片段写入失败", nil)
		}
		return
	}
	if res.SnapshotReady {
		persistStreamSnapshot(ctx, sess.ID)
	}
	if writeDur > 200*time.Millisecond {
		logger.Logger.Warn("流式片段写入耗时偏高", zap.String("upload_id", sess.ID),
			zap.Uint64("offset", offset), zap.Int("bytes", len(data)), zap.Duration("write", writeDur))
	}
	response.WriteHTTP(c, http.StatusOK, 200, "ok", gin.H{
		"offset": offset, "length": len(data),
		"received_bytes": res.ReceivedBytes, "complete": res.Complete,
	})
}

// HandlerFuncUploadVerify 修复流程：逐块比对客户端期望哈希，丢弃不匹配区间。
//
// 只在 complete 的整文件校验失败后调用。客户端分页发送每块的 blake3（默认 1MiB 一块），
// 服务端从临时文件回读对应块、比对；不一致的块从已接收区间里剔除并返回其字节范围，
// 客户端只重传这些范围，然后重新 complete。
func HandlerFuncUploadVerify(db *gorm.DB) gin.HandlerFunc {
	return func(c *gin.Context) {
		claims, ok := c.Get("UserInfo")
		if !ok || claims == nil {
			response.WriteHTTP(c, http.StatusOK, 401, "请先登录", nil)
			return
		}
		userID := uint(claims.(*token.Claims).UserID)

		var req uploadVerifyReq
		if err := c.ShouldBindJSON(&req); err != nil || req.UploadID == "" {
			response.WriteHTTP(c, http.StatusOK, 400, "参数无效", nil)
			return
		}
		if req.BlockSize < verifyBlockMin || req.BlockSize > verifyBlockMax || req.BlockSize%verifyBlockMin != 0 {
			response.WriteHTTP(c, http.StatusOK, 400, "块大小无效", nil)
			return
		}
		if req.StartBlock < 0 {
			response.WriteHTTP(c, http.StatusOK, 400, "起始块无效", nil)
			return
		}
		raw, err := hex.DecodeString(req.Hashes)
		if err != nil || len(raw) == 0 || len(raw)%synccore.HashSize != 0 {
			response.WriteHTTP(c, http.StatusOK, 400, "哈希页格式错误", nil)
			return
		}
		count := len(raw) / synccore.HashSize
		if count > verifyHashPage {
			response.WriteHTTP(c, http.StatusOK, 400, "单次校验块数过多", nil)
			return
		}

		ctx := context.Background()
		sess, err := upload_store.Global.Get(ctx, req.UploadID)
		if errors.Is(err, upload_store.ErrNotFound) {
			response.WriteHTTP(c, http.StatusOK, 404, "会话不存在，请重新初始化上传", nil)
			return
		}
		if err != nil {
			response.WriteHTTP(c, http.StatusOK, 500, "查询会话失败", nil)
			return
		}
		if sess.UserID != userID || !sess.Streaming {
			response.WriteHTTP(c, http.StatusOK, 403, "无权访问该上传会话", nil)
			return
		}
		if !sess.QuickShare && !checkFilePath(c, db, sess.TargetPath) {
			return
		}
		if !checkUploadStage(c, db, sess) {
			return
		}

		// 与 complete/init 串行：避免边校验边收片/边落盘。
		unlock := lockUploadCommit(req.UploadID)
		defer unlock()
		if err := ensureStreamReceiver(ctx, sess); err != nil {
			logger.Logger.Error("初始化流式接收器失败", zap.String("upload_id", req.UploadID), zap.Error(err))
			response.WriteHTTP(c, http.StatusOK, 500, "查询接收状态失败", nil)
			return
		}

		total := uint64(sess.TotalSize)
		block := uint64(req.BlockSize)
		received, err := synccore.StreamReceived(req.UploadID)
		if err != nil {
			response.WriteHTTP(c, http.StatusOK, 500, "查询接收进度失败", nil)
			return
		}
		bad := make([][2]uint64, 0)
		for i := 0; i < count; i++ {
			offset := uint64(req.StartBlock+int64(i)) * block
			if offset >= total {
				break
			}
			length := block
			if offset+length > total {
				length = total - offset
			}
			got, herr := synccore.StreamBlockHash(req.UploadID, offset, length)
			if herr != nil {
				logger.Logger.Error("计算块哈希失败", zap.String("upload_id", req.UploadID), zap.Uint64("offset", offset), zap.Error(herr))
				response.WriteHTTP(c, http.StatusOK, 500, "计算块哈希失败", nil)
				return
			}
			expected := raw[i*synccore.HashSize : (i+1)*synccore.HashSize]
			if bytes.Equal(got, expected) {
				continue
			}
			res, derr := synccore.StreamDrop(req.UploadID, offset, length)
			if derr != nil {
				response.WriteHTTP(c, http.StatusOK, 500, "标记坏块失败", nil)
				return
			}
			received = uint64(res.ReceivedBytes)
			if n := len(bad); n > 0 && bad[n-1][1] == offset {
				bad[n-1][1] = offset + length
			} else {
				bad = append(bad, [2]uint64{offset, offset + length})
			}
		}
		if len(bad) > 0 {
			logger.Logger.Warn("整文件校验定位到坏区间，要求客户端重传",
				zap.String("upload_id", req.UploadID), zap.Int("ranges", len(bad)))
		}
		response.WriteHTTP(c, http.StatusOK, 200, "ok", gin.H{
			"bad": bad, "received_bytes": received,
		})
	}
}

// completeStreamUpload 流式会话的 complete：收齐 → 整文件 blake3 校验 → 统一收尾。
// 校验失败返回 422 verify_failed 并保留会话，客户端走 /upload/verify 按块修复后重试。
func completeStreamUpload(c *gin.Context, ctx context.Context, db *gorm.DB, redisClient *redis.Client,
	engine *sync.Engine, sess *upload_store.Session, uploadID, deviceID string, userID uint) {
	if err := ensureStreamReceiver(ctx, sess); err != nil {
		logger.Logger.Error("初始化流式接收器失败", zap.String("upload_id", uploadID), zap.Error(err))
		response.WriteHTTP(c, http.StatusOK, 500, "接收状态异常", nil)
		return
	}
	received, err := synccore.StreamReceived(uploadID)
	if err != nil {
		logger.Logger.Error("读取流式进度失败", zap.String("upload_id", uploadID), zap.Error(err))
		response.WriteHTTP(c, http.StatusOK, 500, "读取上传进度失败", nil)
		return
	}
	if received < uint64(sess.TotalSize) {
		missing, _ := synccore.StreamMissingJSON(uploadID)
		response.WriteHTTP(c, http.StatusOK, 400, "数据未收齐", gin.H{
			"received_bytes": received, "missing": json.RawMessage(missing),
		})
		return
	}
	// finalize 成功后接收器会被移除；先落一次区间快照，Move/写库失败后的重试还能恢复。
	persistStreamSnapshot(ctx, uploadID)
	expected, derr := decodeFileHash(sess.FileHash)
	if derr != nil {
		response.WriteHTTP(c, http.StatusOK, 500, "会话文件哈希损坏", nil)
		return
	}
	tFinalize := time.Now()
	hash, ferr := synccore.StreamFinalize(uploadID, expected)
	finalizeDur := time.Since(tFinalize)
	if ferr != nil {
		if errors.Is(ferr, synccore.ErrVerify) {
			logger.Logger.Warn("整文件校验失败，等待客户端按块修复", zap.String("upload_id", uploadID),
				zap.Duration("finalize", finalizeDur))
			response.WriteHTTP(c, http.StatusOK, 422, "整文件校验失败，请按块修复后重试", gin.H{
				"verify_failed": true, "received_bytes": received,
			})
		} else {
			logger.Logger.Error("整文件校验失败", zap.String("upload_id", uploadID), zap.Error(ferr))
			response.WriteHTTP(c, http.StatusOK, 500, "文件校验失败", nil)
		}
		return
	}
	logger.Logger.Info("流式上传校验通过", zap.String("upload_id", uploadID), zap.String("path", sess.TargetPath),
		zap.Int64("size", sess.TotalSize), zap.Duration("finalize", finalizeDur))
	finishVerifiedUpload(c, db, redisClient, engine, sess, uploadID, deviceID, userID, hex.EncodeToString(hash))
}

// decodeFileHash 解析会话里的整文件哈希（hex）。
func decodeFileHash(text string) ([]byte, error) {
	raw, err := hex.DecodeString(text)
	if err != nil || len(raw) != synccore.HashSize {
		return nil, errors.New("文件哈希格式错误")
	}
	return raw, nil
}
