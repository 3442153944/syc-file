package file

import (
	"context"
	"errors"
	"io"
	"net/http"
	"strconv"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/redis/go-redis/v9"
	"go.uber.org/zap"
	"gorm.io/gorm"

	"syc-file/pkg/logger"
	"syc-file/pkg/response"
	"syc-file/pkg/synccore"
	"syc-file/pkg/token"
	"syc-file/pkg/upload_store"
)

// HandlerFuncUploadChunk 收片段。
//
// 上传协议 v2（streaming）：body 是文件里 [offset, offset+len) 的任意一段，服务端定位写、
// 合并区间；没有 index/分片概念，也没有 attempt_id 语义（重复写同样的字节是幂等的）。
//
// 旧分片协议保留给尚未升级的客户端：按 index 收整片并交给分片接收器。
func HandlerFuncUploadChunk(db *gorm.DB, _ *redis.Client) gin.HandlerFunc {
	return func(c *gin.Context) {
		claims, ok := c.Get("UserInfo")
		if !ok || claims == nil {
			response.WriteHTTP(c, http.StatusOK, 401, "请先登录", nil)
			return
		}
		userID := uint(claims.(*token.Claims).UserID)

		uploadID := firstNonEmpty(c.Query("upload_id"), c.GetHeader("Upload-Id"))
		if uploadID == "" {
			response.WriteHTTP(c, http.StatusOK, 400, "缺少 upload_id", nil)
			return
		}

		ctx := context.Background()
		sess, err := upload_store.Global.Get(ctx, uploadID)
		if errors.Is(err, upload_store.ErrNotFound) {
			response.WriteHTTP(c, http.StatusOK, 404, "会话不存在，请重新初始化上传", nil)
			return
		}
		if err != nil {
			response.WriteHTTP(c, http.StatusOK, 500, "查询会话失败", nil)
			return
		}
		if sess.UserID != userID {
			response.WriteHTTP(c, http.StatusOK, 403, "无权访问该上传会话", nil)
			return
		}
		if !sess.QuickShare && !checkFilePath(c, db, sess.TargetPath) {
			return
		}
		if !checkUploadStage(c, db, sess) {
			return
		}

		if sess.Streaming {
			handleStreamWrite(c, ctx, sess)
			return
		}

		// ---- 旧分片协议 ----
		indexStr := firstNonEmpty(c.Query("index"), c.GetHeader("Chunk-Index"))
		if indexStr == "" {
			response.WriteHTTP(c, http.StatusOK, 400, "缺少 upload_id 或 index", nil)
			return
		}
		attemptID := firstNonEmpty(c.Query("attempt_id"), c.GetHeader("Chunk-Attempt-Id"))
		if len(attemptID) > 128 {
			response.WriteHTTP(c, http.StatusOK, 400, "attempt_id 过长", nil)
			return
		}
		index, err := strconv.Atoi(indexStr)
		if err != nil || index < 0 {
			response.WriteHTTP(c, http.StatusOK, 400, "index 非法", nil)
			return
		}
		if index >= sess.ChunkCount {
			response.WriteHTTP(c, http.StatusOK, 400, "index 越界", nil)
			return
		}

		// 读取分片 body，限制最大长度为 chunk_size，防止超大 body 打爆内存
		c.Request.Body = http.MaxBytesReader(c.Writer, c.Request.Body, sess.ChunkSize)
		data, err := io.ReadAll(c.Request.Body)
		if err != nil {
			response.WriteHTTP(c, http.StatusOK, 400, "分片过大或读取失败", nil)
			return
		}

		// 校验分片长度：非末片须等于 chunk_size，末片等于剩余字节（Rust 侧还会再校验一次）
		expectedLen := sess.ChunkSize
		if index == sess.ChunkCount-1 {
			expectedLen = sess.TotalSize - int64(index)*sess.ChunkSize
		}
		if int64(len(data)) != expectedLen {
			response.WriteHTTP(c, http.StatusOK, 400, "分片长度与描述不符", nil)
			return
		}

		// 请求体读取期间会话可被放弃/完成。锁内重查会话，再执行不可分割的接收提交。
		unlock := lockUploadCommit(uploadID)
		defer unlock()
		if c.Request.Context().Err() != nil {
			return
		}
		sess, err = upload_store.Global.Get(ctx, uploadID)
		if errors.Is(err, upload_store.ErrNotFound) {
			response.WriteHTTP(c, http.StatusOK, 404, "会话已结束", nil)
			return
		}
		if err != nil {
			response.WriteHTTP(c, http.StatusOK, 500, "查询会话失败", nil)
			return
		}
		if sess.Status == "completed" {
			response.WriteHTTP(c, http.StatusOK, 409, "上传已完成，不接受迟到分片", nil)
			return
		}
		if !sess.QuickShare && !checkFilePath(c, db, sess.TargetPath) {
			return
		}

		// 1) 确保 Rust receiver 在线（进程重启后从 Redis persisted 位图恢复）
		tEnsure := time.Now()
		if err := ensureReceiver(ctx, sess); err != nil {
			logger.Logger.Error("初始化分片接收器失败", zap.String("upload_id", uploadID), zap.Error(err))
			response.WriteHTTP(c, http.StatusOK, 500, "分片接收失败", nil)
			return
		}
		ensureDur := time.Since(tEnsure)

		// 2) 整块交给 Rust：落 pending、幂等重复判定、abandoned 判定都在接收器内
		tAccept := time.Now()
		result, err := synccore.ReceiverAccept(uploadID, index, data, attemptID)
		acceptDur := time.Since(tAccept)
		if err != nil {
			switch {
			case errors.Is(err, synccore.ErrReceiverAbandoned):
				response.WriteHTTP(c, http.StatusOK, 409, "该分片尝试已放弃", nil)
			case errors.Is(err, synccore.ErrReceiverNotFound):
				logger.Logger.Error("分片接收器缺失", zap.String("upload_id", uploadID), zap.Int("index", index))
				response.WriteHTTP(c, http.StatusOK, 500, "分片写入失败", nil)
			default:
				logger.Logger.Error("分片接收失败", zap.String("upload_id", uploadID),
					zap.Int("index", index), zap.Error(err))
				response.WriteHTTP(c, http.StatusOK, 500, "分片写入失败", nil)
			}
			return
		}
		if acceptDur > 200*time.Millisecond {
			logger.Logger.Warn("分片接收耗时偏高", zap.String("upload_id", uploadID), zap.Int("index", index),
				zap.Duration("ensure", ensureDur), zap.Duration("accept", acceptDur), zap.Int("received", result.Received))
		}
		if result.Duplicate {
			response.WriteHTTP(c, http.StatusOK, 200, "分片已确认", gin.H{"index": index})
			return
		}
		if result.SnapshotReady {
			persistReceiverSnapshot(ctx, uploadID, sess.ChunkCount)
		}
		response.WriteHTTP(c, http.StatusOK, 200, "ok", gin.H{
			"index": index, "received": result.Received, "chunk_count": sess.ChunkCount, "complete": result.Complete,
		})
	}
}

// ensureReceiver 确保 uploadID 对应的旧分片接收器已注册（调用方须持有 uploadCommitLock）。
// 慢路径（首次分片 / 进程重启后首个请求）：从 Redis 的【persisted】位图恢复已收分片。
func ensureReceiver(ctx context.Context, sess *upload_store.Session) error {
	if synccore.ReceiverExists(sess.ID) {
		return nil
	}
	bitmap, err := upload_store.Global.Bitmap(ctx, sess.ID)
	if err != nil {
		return err
	}
	bitmap = normalizePersistedBitmap(bitmap, sess.ChunkCount)
	_, err = synccore.ReceiverOpen(
		sess.ID, sess.TempPath,
		uint64(sess.TotalSize), uint64(sess.ChunkSize), sess.ChunkCount,
		bitmap, uploadSessionTTL,
	)
	return err
}

// normalizePersistedBitmap 把 Redis 里读到的位图规范成 Rust receiver 要求的精确长度
// need = ceil(chunkCount/8)。旧版本 SETBIT 维护的位图可能短于 need，补 0/截断即可。
func normalizePersistedBitmap(bitmap []byte, chunkCount int) []byte {
	need := (chunkCount + 7) / 8
	if need <= 0 || len(bitmap) == 0 {
		return nil
	}
	if len(bitmap) >= need {
		return bitmap[:need]
	}
	padded := make([]byte, need)
	copy(padded, bitmap)
	return padded
}

// persistReceiverSnapshot 把 receiver 的【已落盘】位图写入 Redis 快照，成功后 ack 清 dirty。
// 失败只记 warn（不 ack，下个快照间隔重试）——分片本身仍在 Rust/磁盘上，不影响正确性。
func persistReceiverSnapshot(ctx context.Context, uploadID string, chunkCount int) {
	bits, err := synccore.ReceiverBitmapPersisted(uploadID, chunkCount)
	if err != nil {
		logger.Logger.Warn("导出已落盘分片位图失败", zap.String("upload_id", uploadID), zap.Error(err))
		return
	}
	if err := upload_store.Global.PersistBitmap(ctx, uploadID, bits, uploadSessionTTL); err != nil {
		logger.Logger.Warn("持久化分片位图快照失败", zap.String("upload_id", uploadID), zap.Error(err))
		return
	}
	if err := synccore.ReceiverSnapshotAck(uploadID); err != nil {
		logger.Logger.Warn("确认分片位图快照失败", zap.String("upload_id", uploadID), zap.Error(err))
	}
}

func firstNonEmpty(vals ...string) string {
	for _, v := range vals {
		if v != "" {
			return v
		}
	}
	return ""
}
