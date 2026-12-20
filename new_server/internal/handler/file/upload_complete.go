package file

import (
	"context"
	"encoding/hex"
	"encoding/json"
	"errors"
	"net/http"
	"os"
	"path/filepath"
	"syc-file/pkg/response"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/redis/go-redis/v9"
	"go.uber.org/zap"
	"gorm.io/gorm"

	"syc-file/internal/model"
	"syc-file/internal/sync"
	"syc-file/internal/thumb"
	"syc-file/pkg/logger"
	"syc-file/pkg/synccore"
	"syc-file/pkg/token"
	"syc-file/pkg/upload_store"
)

// HandlerFuncUploadComplete 分片上传第三步：收齐后整体校验并原子落盘。
//
//	→ ensureReceiver + ReceiverFlush：把 Rust receiver 里 pending 的分片批量定位写落盘
//	→ ReceiverBitmapAccepted 判收齐（内存已收但未落盘的片也算收到，missing 响应形状不变）
//	→ persisted 位图快照写 Redis（finalize 成功但 Move 失败时重试可从 Redis 恢复）
//	→ synccore.ReceiverFinalize：Rust 先 flush；正常路径用收片期增量哈希做 O(片数) 叶子/Merkle 比对
//	  和 O(1) 整文件哈希收尾（不再整文件重读/并行重算）；重启恢复、快传秒传、hash_wait 超限等
//	  才回退全量 fc_finalize。成功时 receiver 已被 Rust 移除；坏块返回 422 + bad_index
//	  （Rust 已清该片位，客户端补传即可）
//	→ synccore.Move：临时文件原子 rename 到目标
//	→ 写 file 表 / upload_history completed
//	→ 删 Redis 会话（临时文件已随 Move 消失）
func HandlerFuncUploadComplete(db *gorm.DB, redisClient *redis.Client, engine *sync.Engine) gin.HandlerFunc {
	return func(c *gin.Context) {
		claims, ok := c.Get("UserInfo")
		if !ok || claims == nil {
			response.WriteHTTP(c, http.StatusOK, 401, "请先登录", nil)
			return
		}
		userID := uint(claims.(*token.Claims).UserID)

		// 客户端统一发 JSON body（与 init 一致）；兼容 query/header 回退以防万一
		var req struct {
			UploadID string `json:"upload_id"`
			DeviceID string `json:"device_id"`
		}
		_ = c.ShouldBindJSON(&req)
		deviceID := firstNonEmpty(req.DeviceID, c.Query("device_id"), c.GetHeader("Device-Id"), c.PostForm("device_id"))
		uploadID := firstNonEmpty(req.UploadID, c.Query("upload_id"), c.GetHeader("Upload-Id"), c.PostForm("upload_id"))
		if uploadID == "" {
			response.WriteHTTP(c, http.StatusOK, 400, "缺少 upload_id", nil)
			return
		}

		unlock := lockUploadCommit(uploadID)
		defer unlock()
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

		// complete在网络断开时可能已经成功：重试必须返回同一结果，不能再次移动文件。
		if sess.Status == "completed" && sess.QuickShare {
			var result gin.H
			if json.Unmarshal([]byte(sess.ResultJSON), &result) != nil {
				response.WriteHTTP(c, http.StatusOK, 500, "完成结果损坏", nil)
				return
			}
			shareCode, _ := result["share_code"].(string)
			if _, active := lookupShareLink(db, redisClient, shareCode); !active {
				response.WriteHTTP(c, http.StatusOK, 404, "分享已失效", nil)
				return
			}
			response.WriteHTTP(c, http.StatusOK, 200, "ok", result)
			return
		}

		// 上传协议 v2：没有分片位图/叶子；整文件 blake3 校验，失败时客户端按块修复。
		if sess.Streaming {
			completeStreamUpload(c, ctx, db, redisClient, engine, sess, uploadID, deviceID, userID)
			return
		}

		// 确保 Rust receiver 在线：进程重启后的首个 complete 从 Redis persisted 位图恢复，
		// 然后把 pending（乱序/相邻分片）批量定位写落盘。IO 错误可让客户端重试 complete。
		tEnsure := time.Now()
		if err := ensureReceiver(ctx, sess); err != nil {
			logger.Logger.Error("初始化分片接收器失败", zap.String("upload_id", uploadID), zap.Error(err))
			response.WriteHTTP(c, http.StatusOK, 500, "分片接收失败", nil)
			return
		}
		ensureDur := time.Since(tEnsure)
		tFlush := time.Now()
		if _, err := synccore.ReceiverFlush(uploadID); err != nil {
			logger.Logger.Error("分片落盘失败", zap.String("upload_id", uploadID), zap.Error(err))
			response.WriteHTTP(c, http.StatusOK, 500, "分片写入失败", nil)
			return
		}
		flushDur := time.Since(tFlush)

		// 必须收齐所有分片。用 receiver 的 accepted 位图而不是 Redis：Redis 只是周期性快照，
		// 内存里已接受但尚未落盘/尚未快照的片不能在 complete 时被误判缺失。
		tBitmap := time.Now()
		bitmap, err := synccore.ReceiverBitmapAccepted(uploadID, sess.ChunkCount)
		if err != nil {
			logger.Logger.Error("查询分片状态失败", zap.String("upload_id", uploadID), zap.Error(err))
			response.WriteHTTP(c, http.StatusOK, 500, "查询分片状态失败", nil)
			return
		}
		bitmapDur := time.Since(tBitmap)
		missing := upload_store.MissingChunks(bitmap, sess.ChunkCount)
		if len(missing) > 0 {
			response.WriteHTTP(c, http.StatusOK, 400, "分片未收齐", gin.H{
				"missing": missing, "received": sess.ChunkCount - len(missing), "chunk_count": sess.ChunkCount,
			})
			return
		}

		// finalize 前无条件写一次 persisted 位图快照：ReceiverFinalize 成功后 receiver 会被 Rust
		// 移除，若随后 Move/写库失败，重试 complete 只能靠 Redis 里这份快照恢复。失败仅 warn。
		tSnapshot := time.Now()
		if bits, berr := synccore.ReceiverBitmapPersisted(uploadID, sess.ChunkCount); berr != nil {
			logger.Logger.Warn("导出已落盘分片位图失败", zap.String("upload_id", uploadID), zap.Error(berr))
		} else if perr := upload_store.Global.PersistBitmap(ctx, uploadID, bits, uploadSessionTTL); perr != nil {
			logger.Logger.Warn("持久化分片位图快照失败", zap.String("upload_id", uploadID), zap.Error(perr))
		}
		snapshotDur := time.Since(tSnapshot)

		// 解码会话里的叶子哈希与树根，做整体校验
		tDecode := time.Now()
		leaves, err := hex.DecodeString(sess.Leaves)
		if err != nil {
			response.WriteHTTP(c, http.StatusOK, 500, "会话叶子哈希损坏", nil)
			return
		}
		expectedRoot, err := hex.DecodeString(sess.MerkleRoot)
		if err != nil {
			response.WriteHTTP(c, http.StatusOK, 500, "会话树根损坏", nil)
			return
		}
		decodeDur := time.Since(tDecode)

		// Rust：flush 全部 pending；正常 upload 走增量校验快路径（收片期已算好分片/整文件哈希，
		// 这里只做 O(片数) 叶子/Merkle 比对 + hasher 收尾，不重读整文件）；只有重启恢复、
		// 快传秒传、hash_wait 超限等场景才回退全量 fc_finalize。
		// 成功时 receiver 已由 Rust 移除（不必再 close）；坏块时 Rust 已清该片位并保留 receiver。
		tFinalize := time.Now()
		fileHash, badIndex, err := synccore.ReceiverFinalize(uploadID, leaves, expectedRoot)
		if err != nil {
			switch {
			case errors.Is(err, synccore.ErrLeafMismatch) && badIndex >= 0:
				// 定位到坏块：Rust 已清其接收/落盘位，客户端重传该片后再次 complete 即可
				logger.Logger.Warn("finalize 分片校验失败", zap.String("upload_id", uploadID), zap.Int64("bad_index", badIndex))
				response.WriteHTTP(c, http.StatusOK, 422, "分片校验失败，请重传指定分片", gin.H{
					"bad_index": badIndex,
				})
			case errors.Is(err, synccore.ErrRootMismatch), errors.Is(err, synccore.ErrSizeMismatch):
				// 树根/尺寸对不上：按既定取舍让客户端整份重传
				logger.Logger.Warn("finalize 整体校验失败", zap.String("upload_id", uploadID), zap.Error(err))
				response.WriteHTTP(c, http.StatusOK, 422, "整体校验失败，请重新上传", nil)
			default:
				logger.Logger.Error("finalize 失败", zap.String("upload_id", uploadID), zap.Error(err))
				response.WriteHTTP(c, http.StatusOK, 500, "文件校验失败", nil)
			}
			return
		}
		finalizeDur := time.Since(tFinalize)

		fileHashHex := hex.EncodeToString(fileHash)
		// 额外一致性：服务端算出的整文件哈希须与客户端描述一致
		if sess.FileHash != "" && fileHashHex != sess.FileHash {
			logger.Logger.Warn("整文件哈希与描述不一致", zap.String("upload_id", uploadID),
				zap.String("got", fileHashHex), zap.String("want", sess.FileHash))
			response.WriteHTTP(c, http.StatusOK, 422, "整体校验失败，请重新上传", nil)
			return
		}

		logger.Logger.Info("分片上传阶段耗时", zap.String("upload_id", uploadID), zap.String("path", sess.TargetPath),
			zap.Duration("ensure", ensureDur), zap.Duration("flush", flushDur), zap.Duration("bitmap", bitmapDur),
			zap.Duration("snapshot", snapshotDur), zap.Duration("decode", decodeDur),
			zap.Duration("finalize", finalizeDur))
		finishVerifiedUpload(c, db, redisClient, engine, sess, uploadID, deviceID, userID, fileHashHex)
	}
}

// finishVerifiedUpload 校验通过后的统一收尾：原子落盘 → 快传/普通两种完成分支 → 写库/派发 → 响应。
// 分片协议与流式协议共用，避免两套收尾逻辑漂移。
func finishVerifiedUpload(c *gin.Context, db *gorm.DB, redisClient *redis.Client, engine *sync.Engine,
	sess *upload_store.Session, uploadID, deviceID string, userID uint, fileHashHex string) {
	ctx := context.Background()

	// 原子落盘
	if !sess.QuickShare && !checkFilePath(c, db, sess.TargetPath) {
		return
	}
	if !sess.QuickShare {
		// 两台设备可同时通过 init。完成时必须在同一路径锁下重新判断版本，
		// 并一直持有到落盘和同步记录更新结束，不能只依赖不同 uploadID 的锁。
		unlockPath := lockEdit(sess.TargetPath)
		defer unlockPath()
		if sess.Sync {
			_, statErr := os.Stat(sess.TargetPath)
			if statErr != nil && !os.IsNotExist(statErr) {
				response.WriteHTTP(c, http.StatusOK, 500, "读取目标状态失败", nil)
				return
			}
			current := ""
			if statErr == nil {
				current = pathHash(db, userID, sess.TargetPath)
			}
			if !canPublishSync(statErr == nil, current, sess.BaseHash, fileHashHex) {
				if engine != nil && statErr == nil {
					engine.ReportUploadConflict(userID, deviceID, sess.TargetPath, sess.FileName, sess.TotalSize, fileHashHex, sess.BaseHash)
				}
				response.WriteHTTP(c, http.StatusOK, 409, "传输期间目标已改变，保留本地分叉", gin.H{"conflict": true, "server_hash": current})
				return
			}
		}
	}
	tMove := time.Now()
	if err := synccore.Move(sess.TempPath, sess.TargetPath); err != nil {
		logger.Logger.Error("落盘失败", zap.String("upload_id", uploadID), zap.String("dst", sess.TargetPath), zap.Error(err))
		response.WriteHTTP(c, http.StatusOK, 500, "落盘失败", nil)
		return
	}
	logger.Logger.Info("上传完成落盘", zap.String("upload_id", uploadID), zap.String("path", sess.TargetPath),
		zap.Int64("size", sess.TotalSize), zap.Duration("move", time.Since(tMove)))

	// 粘贴快传：文件已落到 quickshare 目标路径，这里不建 file 记录、不交同步引擎，
	// 直接生成分享记录。响应 data 用 finalizeShareLink 的原值，形状与旧单发快传接口一致。
	if sess.QuickShare {
		expireMinutes := quickShareExpireMinutesFor(db, userID)
		_, respData, serr := finalizeShareLink(db, redisClient, userID, sess.TargetPath, sess.FileName,
			filepath.Base(sess.TargetPath), "disk", sess.TotalSize, expireMinutes, false, true)
		if serr != nil {
			_ = upload_store.Global.Delete(ctx, uploadID)
			_ = os.Remove(sess.TargetPath)
			logger.Logger.Error("写入快传分享记录失败", zap.String("upload_id", uploadID), zap.Error(serr))
			response.WriteHTTP(c, http.StatusOK, 500, "写入分享记录失败", nil)
			return
		}

		resultJSON, encodeErr := json.Marshal(respData)
		if encodeErr != nil {
			response.WriteHTTP(c, http.StatusOK, 500, "序列化完成结果失败", nil)
			return
		}
		if err := upload_store.Global.Complete(ctx, uploadID, string(resultJSON), time.Duration(expireMinutes)*time.Minute); err != nil {
			logger.Logger.Error("保存快传完成结果失败", zap.String("upload_id", uploadID), zap.Error(err))
			response.WriteHTTP(c, http.StatusOK, 500, "保存完成结果失败", nil)
			return
		}
		logger.Logger.Info("快传上传完成", zap.Uint("user_id", userID), zap.String("path", sess.TargetPath),
			zap.Int64("size", sess.TotalSize))
		response.WriteHTTP(c, http.StatusOK, 200, "ok", respData)
		return
	}

	// 写 file 表：目标在同步文件夹内 → 交给 sync 引擎（维护 trunk + 向其它设备派发拉取）；
	// 否则按普通存储 upsert。二者只能其一，避免重复写 File 行。
	var fileID uint64
	var handled bool
	if engine != nil {
		var herr error
		handled, herr = engine.HandleUploadComplete(userID, deviceID, sess.TargetPath, sess.FileName, sess.TotalSize, fileHashHex)
		if herr != nil {
			logger.Logger.Warn("同步派发失败", zap.String("path", sess.TargetPath), zap.Error(herr))
		}
		if handled {
			fileID = lookupFileID(db, userID, sess.TargetPath)
		}
	}
	if !handled {
		mirrorToTrunk(engine, userID, sess.TargetPath, sess.FileName, sess.TotalSize, fileHashHex)
		id, ferr := upsertFileRecord(db, userID, sess.TargetPath, sess.FileName, sess.TotalSize, fileHashHex)
		if ferr != nil {
			logger.Logger.Error("写入文件记录失败", zap.String("path", sess.TargetPath), zap.Error(ferr))
		}
		fileID = id
	}
	if sess.HistoryID > 0 {
		now := time.Now()
		db.Model(&model.UploadHistory{}).Where("id = ?", sess.HistoryID).Updates(map[string]interface{}{
			"upload_status": "completed",
			"progress":      100,
			"completed_at":  &now,
		})
	}

	// 清理会话（临时文件已随 Move 消失）
	_ = upload_store.Global.Delete(ctx, uploadID)

	// 图片异步生成缩略图：用户在列表里看到这个文件时通常已经有了（非图片/未启用时无操作）
	thumb.Enqueue(sess.TargetPath)

	logger.Logger.Info("上传完成", zap.Uint("user_id", userID), zap.String("path", sess.TargetPath),
		zap.Int64("size", sess.TotalSize), zap.Uint64("file_id", fileID), zap.Bool("synced", handled))

	response.WriteHTTP(c, http.StatusOK, 200, "上传成功", gin.H{
		"file_id": fileID, "file_name": sess.FileName, "storage_path": sess.TargetPath,
		"file_size": sess.TotalSize, "file_hash": fileHashHex, "synced": handled,
	})
}

// mirrorToTrunk 文件没落在 trunk 前缀下时，看它是不是服务端机器上某同步文件夹的本地镜像目录：
// 是的话把新内容并进 trunk 并向各设备广播（否则这次上传/编辑永远传不到其它设备）。
// 失败只记日志，不影响上传本身；文件记录仍按原样登记在镜像路径下。
func mirrorToTrunk(engine *sync.Engine, userID uint, fullPath, name string, size int64, hash string) {
	if engine == nil {
		return
	}
	if _, err := engine.HandleMirrorEdit(userID, fullPath, name, size, hash); err != nil {
		logger.Logger.Warn("镜像目录文件同步到 trunk 失败", zap.String("path", fullPath), zap.Error(err))
	}
}

// lookupFileID 按 用户+路径 查 File 行 id（sync 引擎已建/更记录后取 id 用于响应）。
func lookupFileID(db *gorm.DB, userID uint, fullPath string) uint64 {
	var f model.File
	if err := db.Select("id").Where("user_id = ? AND file_path = ?", userID, fullPath).First(&f).Error; err != nil {
		return 0
	}
	return f.ID
}

// canPublishSync 允许同内容幂等重试。目标消失或未经确认的新文件不得覆盖现有内容。
func canPublishSync(exists bool, current, base, incoming string) bool {
	if !exists {
		return base == ""
	}
	return current != "" && (current == base || current == incoming)
}
