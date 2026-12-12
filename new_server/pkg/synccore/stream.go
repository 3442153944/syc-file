package synccore

/*
#include <stdlib.h>
#include "sys_core.h"
*/
import "C"

import (
	"time"
	"unsafe"
)

// 流式接收器（上传协议 v2）的 Go 薄封装，对应 ABI v6 的 fc_stream_* 系列。
//
// 职责边界与旧 receiver 相同：
//   - Go：HTTP/鉴权/会话元数据/低频 Redis 快照与重启恢复；
//   - Rust：区间合并、定位写、整文件 blake3 校验、坏块比对/剔除。
//
// 没有分片网格：客户端发任意 [offset, offset+len) 段；complete 用整文件哈希校验。

// StreamResult 一次 write/drop/flush 的进度快照。
type StreamResult struct {
	ReceivedBytes int64 // 已覆盖字节数（区间合并后，不重复计数）
	Complete      bool  // 已覆盖 [0,total_size)
	SnapshotReady bool  // dirty 且距上次快照信号 >= 快照间隔
}

func streamResultFromC(r *C.fc_stream_result) StreamResult {
	return StreamResult{
		ReceivedBytes: int64(r.received_bytes),
		Complete:      r.complete != 0,
		SnapshotReady: r.snapshot_ready != 0,
	}
}

// StreamOpen 打开/注册流式接收器。intervals 为 Redis 快照里的已接收区间 JSON
// （`[[start,end],...]`，空串 = 新会话）。created=true 表示本次新建。
func StreamOpen(uploadID, path string, totalSize uint64, intervals string, ttl time.Duration) (created bool, err error) {
	cid := C.CString(uploadID)
	defer C.free(unsafe.Pointer(cid))
	cpath := C.CString(path)
	defer C.free(unsafe.Pointer(cpath))
	var cintervals *C.char
	if intervals != "" {
		cintervals = C.CString(intervals)
		defer C.free(unsafe.Pointer(cintervals))
	}
	var ttlSecs uint64
	if ttl > 0 {
		ttlSecs = uint64(ttl / time.Second)
		if ttlSecs == 0 {
			ttlSecs = 1
		}
	}
	rc := C.fc_stream_open(cid, cpath, C.uint64_t(totalSize), cintervals, C.uint64_t(ttlSecs))
	switch int32(rc) {
	case 0:
		return false, nil
	case 1:
		return true, nil
	default:
		return false, codeToErr(rc)
	}
}

// StreamExists 判断流式接收器是否已注册。
func StreamExists(uploadID string) bool {
	cid := C.CString(uploadID)
	defer C.free(unsafe.Pointer(cid))
	return int32(C.fc_stream_exists(cid)) == 1
}

// StreamWrite 写入一段字节（写盘 + 合并区间 + 更新进度）。
func StreamWrite(uploadID string, offset uint64, data []byte) (StreamResult, error) {
	cid := C.CString(uploadID)
	defer C.free(unsafe.Pointer(cid))
	var out C.fc_stream_result
	rc := C.fc_stream_write(cid, C.uint64_t(offset), bytePtr(data), C.size_t(len(data)), &out)
	if err := codeToErr(rc); err != nil {
		return StreamResult{}, err
	}
	return streamResultFromC(&out), nil
}

// StreamFlush 只刷新活动时间/快照信号。
func StreamFlush(uploadID string) (StreamResult, error) {
	cid := C.CString(uploadID)
	defer C.free(unsafe.Pointer(cid))
	var out C.fc_stream_result
	rc := C.fc_stream_flush(cid, &out)
	if err := codeToErr(rc); err != nil {
		return StreamResult{}, err
	}
	return streamResultFromC(&out), nil
}

// StreamReceived 已覆盖字节数。
func StreamReceived(uploadID string) (uint64, error) {
	cid := C.CString(uploadID)
	defer C.free(unsafe.Pointer(cid))
	rc := C.fc_stream_received(cid)
	if rc < 0 {
		return 0, codeToErr(C.int32_t(int32(rc)))
	}
	return uint64(rc), nil
}

// StreamMissingJSON 缺失区间 JSON `[[start,end],...]`。
func StreamMissingJSON(uploadID string) (string, error) {
	cid := C.CString(uploadID)
	defer C.free(unsafe.Pointer(cid))
	out := C.fc_stream_missing_json(cid)
	if out == nil {
		return "", ErrUnknown
	}
	defer C.fc_free_string(out)
	return C.GoString(out), nil
}

// StreamIntervalsJSON 已接收区间 JSON（Redis 快照用）。
func StreamIntervalsJSON(uploadID string) (string, error) {
	cid := C.CString(uploadID)
	defer C.free(unsafe.Pointer(cid))
	out := C.fc_stream_intervals_json(cid)
	if out == nil {
		return "", ErrUnknown
	}
	defer C.fc_free_string(out)
	return C.GoString(out), nil
}

// StreamBlockHash 计算磁盘上 [offset, offset+len) 的 blake3（修复流程逐块比对）。
func StreamBlockHash(uploadID string, offset, length uint64) ([]byte, error) {
	cid := C.CString(uploadID)
	defer C.free(unsafe.Pointer(cid))
	out := make([]byte, HashSize)
	rc := C.fc_stream_block_hash(cid, C.uint64_t(offset), C.uint64_t(length), bytePtr(out))
	if err := codeToErr(rc); err != nil {
		return nil, err
	}
	return out, nil
}

// StreamDrop 把区间标记为缺失（块哈希不匹配时调用）。
func StreamDrop(uploadID string, offset, length uint64) (StreamResult, error) {
	cid := C.CString(uploadID)
	defer C.free(unsafe.Pointer(cid))
	var out C.fc_stream_result
	rc := C.fc_stream_drop(cid, C.uint64_t(offset), C.uint64_t(length), &out)
	if err := codeToErr(rc); err != nil {
		return StreamResult{}, err
	}
	return streamResultFromC(&out), nil
}

// StreamSnapshotAck Go 成功把快照写入 Redis 后调用。
func StreamSnapshotAck(uploadID string) error {
	cid := C.CString(uploadID)
	defer C.free(unsafe.Pointer(cid))
	return codeToErr(C.fc_stream_snapshot_ack(cid))
}

// StreamFinalize 校验整文件哈希并移除接收器。
// 哈希不一致返回 ErrVerify（接收器保留，可修复后重试）；成功返回整文件哈希。
func StreamFinalize(uploadID string, expected []byte) ([]byte, error) {
	if len(expected) != HashSize {
		return nil, ErrArg
	}
	cid := C.CString(uploadID)
	defer C.free(unsafe.Pointer(cid))
	out := make([]byte, HashSize)
	rc := C.fc_stream_finalize(cid, bytePtr(expected), bytePtr(out))
	if err := codeToErr(rc); err != nil {
		return nil, err
	}
	return out, nil
}

// StreamClose 移除流式接收器（幂等）。
func StreamClose(uploadID string) error {
	cid := C.CString(uploadID)
	defer C.free(unsafe.Pointer(cid))
	return codeToErr(C.fc_stream_close(cid))
}
