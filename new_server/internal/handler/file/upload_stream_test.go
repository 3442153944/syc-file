package file

import (
	"bytes"
	"context"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"testing"

	"github.com/gin-gonic/gin"

	"syc-file/internal/model"
	"syc-file/internal/storage"
	"syc-file/pkg/synccore"
	"syc-file/pkg/upload_store"
)

// streamEnv 托管环境的配额默认只有 20 字节（给其它测试用），流式测试需要放大。
func streamEnv(t *testing.T) *qsTestEnv {
	t.Helper()
	e, _ := managedEnv(t)
	if err := e.db.Model(&model.UploadSpace{}).Where("user_id = ?", 7).
		Update("quota_bytes", int64(16<<20)).Error; err != nil {
		t.Fatal(err)
	}
	return e
}

// 上传协议 v2（流式）的服务端测试：任意区间收片、整文件校验、按块修复、断点续传。

// doRaw 发送原始字节到 chunk/verify 之外的裸接口。
func doRaw(t *testing.T, r *gin.Engine, method, path string, data []byte) (int, map[string]any) {
	t.Helper()
	req := httptest.NewRequest(method, path, bytes.NewReader(data))
	req.Header.Set("Content-Type", "application/octet-stream")
	rec := httptest.NewRecorder()
	r.ServeHTTP(rec, req)
	var out map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil {
		t.Fatalf("响应不是 JSON: %v (%s)", err, rec.Body.String())
	}
	return int(out["code"].(float64)), out
}

func streamHash(t *testing.T, data []byte) string {
	t.Helper()
	hash, err := synccore.HashChunk(data)
	if err != nil {
		t.Fatal(err)
	}
	return hex.EncodeToString(hash)
}

func streamInit(t *testing.T, e *qsTestEnv, name string, total int, hash string) (string, map[string]any) {
	t.Helper()
	code, body := doJSON(t, e.router, http.MethodPost, "/upload/init", map[string]any{
		"path": storage.VirtualRoot, "name": name,
		"total_size": total, "file_hash": hash, "streaming": true,
	})
	if code != 200 {
		t.Fatalf("init: %v", body)
	}
	data := body["data"].(map[string]any)
	return data["upload_id"].(string), data
}

func missingPairs(t *testing.T, raw any) [][2]int64 {
	t.Helper()
	list, ok := raw.([]any)
	if !ok {
		t.Fatalf("missing 不是数组: %T", raw)
	}
	out := make([][2]int64, 0, len(list))
	for _, item := range list {
		pair := item.([]any)
		out = append(out, [2]int64{int64(pair[0].(float64)), int64(pair[1].(float64))})
	}
	return out
}

func TestStreamUploadOutOfOrderCompletes(t *testing.T) {
	e := streamEnv(t)
	e.router.POST("/upload/verify", HandlerFuncUploadVerify(e.db))
	data := bytes.Repeat([]byte("stream-out-of-order!"), 30000) // 630000B
	id, initData := streamInit(t, e, "stream.bin", len(data), streamHash(t, data))
	if initData["streaming"] != true {
		t.Fatalf("init 未标记 streaming: %v", initData)
	}
	if pairs := missingPairs(t, initData["missing"]); len(pairs) != 1 || pairs[0] != [2]int64{0, int64(len(data))} {
		t.Fatalf("新会话 missing 应为整段: %v", pairs)
	}

	third := len(data) / 3
	// 乱序发送三段：尾段 → 首段 → 中段；每次后校验服务端累计进度。
	for _, off := range []int{2 * third, 0, third} {
		code, body := doRaw(t, e.router, http.MethodPost,
			fmt.Sprintf("/upload/chunk?upload_id=%s&offset=%d", id, off), data[off:min(off+third, len(data))])
		if code != 200 {
			t.Fatalf("chunk offset=%d: %v", off, body)
		}
		if got := int64(body["data"].(map[string]any)["received_bytes"].(float64)); got <= 0 {
			t.Fatalf("offset=%d 后 received 应增长: %v", off, body)
		}
	}

	sess, err := upload_store.Global.Get(context.Background(), id)
	if err != nil {
		t.Fatal(err)
	}
	code, body := doJSON(t, e.router, http.MethodPost, "/upload/complete", map[string]any{"upload_id": id})
	if code != 200 {
		t.Fatalf("complete: %v", body)
	}
	got, err := os.ReadFile(sess.TargetPath)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(got, data) {
		t.Fatal("落盘内容与上传内容不一致")
	}
}

func TestStreamUploadVerifyRepairsBadBlock(t *testing.T) {
	e := streamEnv(t)
	e.router.POST("/upload/verify", HandlerFuncUploadVerify(e.db))
	block := int64(verifyBlockMin)
	data := bytes.Repeat([]byte("r"), int(block)*4)
	data = data[:int(block)*4]
	corrupt := append([]byte(nil), data...)
	corrupt[block+100] ^= 0xff // 第 2 块坏

	id, _ := streamInit(t, e, "repair.bin", len(data), streamHash(t, data))
	code, body := doRaw(t, e.router, http.MethodPost,
		fmt.Sprintf("/upload/chunk?upload_id=%s&offset=0", id), corrupt)
	if code != 200 {
		t.Fatalf("chunk: %v", body)
	}
	code, body = doJSON(t, e.router, http.MethodPost, "/upload/complete", map[string]any{"upload_id": id})
	if code != 422 {
		t.Fatalf("坏内容应 422，got %d: %v", code, body)
	}
	if body["data"].(map[string]any)["verify_failed"] != true {
		t.Fatalf("422 应带 verify_failed: %v", body)
	}

	// 客户端按块发期望哈希
	hashes := make([]byte, 0, 4*synccore.HashSize)
	for off := 0; off < len(data); off += int(block) {
		end := min(off+int(block), len(data))
		h, err := synccore.HashChunk(data[off:end])
		if err != nil {
			t.Fatal(err)
		}
		hashes = append(hashes, h...)
	}
	code, body = doJSON(t, e.router, http.MethodPost, "/upload/verify", map[string]any{
		"upload_id": id, "block_size": block, "start_block": 0,
		"hashes": hex.EncodeToString(hashes),
	})
	if code != 200 {
		t.Fatalf("verify: %v", body)
	}
	badRaw := body["data"].(map[string]any)["bad"].([]any)
	if len(badRaw) != 1 {
		t.Fatalf("应定位到 1 个坏区间: %v", badRaw)
	}
	pair := badRaw[0].([]any)
	badStart := int64(pair[0].(float64))
	badEnd := int64(pair[1].(float64))
	if badStart != block || badEnd != 2*block {
		t.Fatalf("坏区间定位错误: [%d,%d)", badStart, badEnd)
	}

	// 只重传坏区间，再 complete
	sess, err := upload_store.Global.Get(context.Background(), id)
	if err != nil {
		t.Fatal(err)
	}
	code, body = doRaw(t, e.router, http.MethodPost,
		fmt.Sprintf("/upload/chunk?upload_id=%s&offset=%d", id, badStart), data[badStart:badEnd])
	if code != 200 {
		t.Fatalf("repair chunk: %v", body)
	}
	code, body = doJSON(t, e.router, http.MethodPost, "/upload/complete", map[string]any{"upload_id": id})
	if code != 200 {
		t.Fatalf("repair complete: %v", body)
	}
	got, err := os.ReadFile(sess.TargetPath)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(got, data) {
		t.Fatal("修复后内容仍不一致")
	}
}

func TestStreamUploadResumeReturnsMissingRanges(t *testing.T) {
	e := streamEnv(t)
	data := bytes.Repeat([]byte("resume!"), 30000) // 210000B
	id, _ := streamInit(t, e, "resume.bin", len(data), streamHash(t, data))
	half := len(data) / 2
	code, body := doRaw(t, e.router, http.MethodPost,
		fmt.Sprintf("/upload/chunk?upload_id=%s&offset=0", id), data[:half])
	if code != 200 {
		t.Fatalf("chunk: %v", body)
	}

	id2, initData := streamInit(t, e, "resume.bin", len(data), streamHash(t, data))
	if id2 != id {
		t.Fatalf("续传应复用同一会话 id: %s != %s", id2, id)
	}
	if got := int64(initData["received_bytes"].(float64)); got != int64(half) {
		t.Fatalf("续传 received_bytes=%d，期望 %d", got, half)
	}
	pairs := missingPairs(t, initData["missing"])
	if len(pairs) != 1 || pairs[0] != [2]int64{int64(half), int64(len(data))} {
		t.Fatalf("续传 missing 错误: %v", pairs)
	}
}

func TestStreamUploadRejectsOutOfBounds(t *testing.T) {
	e := streamEnv(t)
	data := []byte("0123456789")
	id, _ := streamInit(t, e, "bounds.bin", len(data), streamHash(t, data))
	code, body := doRaw(t, e.router, http.MethodPost,
		fmt.Sprintf("/upload/chunk?upload_id=%s&offset=%d", id, len(data)-1), data)
	if code != 400 {
		t.Fatalf("越界 offset 应 400，got %d: %v", code, body)
	}
}
