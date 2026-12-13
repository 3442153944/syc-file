package file

import (
	"bytes"
	"encoding/hex"
	"encoding/json"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/alicebob/miniredis/v2"
	"github.com/gin-gonic/gin"
	"github.com/redis/go-redis/v9"
	"syc-file/internal/model"
	"syc-file/pkg/synccore"
	"syc-file/pkg/token"
)

func TestDownloadReceipt(t *testing.T) {
	e, root := managedEnv(t)
	if err := e.db.AutoMigrate(&model.DownloadHistory{}); err != nil {
		t.Fatal(err)
	}
	data := []byte("0123456789")
	if err := os.WriteFile(filepath.Join(root, "sample.bin"), data, 0600); err != nil {
		t.Fatal(err)
	}
	cache := redis.NewClient(&redis.Options{Addr: miniredis.RunT(t).Addr()})
	defer cache.Close()
	r := gin.New()
	device := "phone"
	r.Use(func(c *gin.Context) { c.Set("UserInfo", &token.Claims{UserID: 7, DeviceID: device}) })
	r.GET("/download", HandlerFuncDownload(e.db, cache))
	r.POST("/receipt", downloadReceipt(e.db, cache))
	r.POST("/history", HandlerFuncDownloadHistory(e.db, cache))
	id := "1234567890abcdef"
	get := func(span string) {
		t.Helper()
		req := httptest.NewRequest("GET", "/download?receipt=1&name=sample.bin&session_id="+id+"&path="+url.QueryEscape(root), nil)
		req.Header.Set("Range", "bytes="+span)
		if span == "0-0" {
			req.Header.Set("X-Download-Init", "1")
		}
		w := httptest.NewRecorder()
		r.ServeHTTP(w, req)
		if w.Code != 206 || w.Header().Get("X-History-ID") == "" {
			t.Fatalf("%s: %d %s", span, w.Code, w.Body.String())
		}
	}
	post := func(event, hash string, want int) {
		t.Helper()
		body, _ := json.Marshal(gin.H{"session_id": id, "event": event, "hash": hash, "size": len(data)})
		w := httptest.NewRecorder()
		r.ServeHTTP(w, httptest.NewRequest("POST", "/receipt", bytes.NewReader(body)))
		if w.Code != want {
			t.Fatalf("%s: %d %s", event, w.Code, w.Body.String())
		}
	}
	check := func(status string) {
		t.Helper()
		var rows []model.DownloadHistory
		if err := e.db.Find(&rows).Error; err != nil || len(rows) != 1 || rows[0].DownloadStatus != status || (rows[0].CompletedAt != nil) != (status == "completed") {
			t.Fatalf("expected %s: %+v %v", status, rows, err)
		}
	}
	get("0-0")
	get("0-0")
	get("5-9")
	get("0-4")
	check("pending")
	_, body := doJSON(t, r, "POST", "/history", gin.H{"pageNum": 1, "pageSize": 20})
	if body["data"].(map[string]any)["list"].([]any)[0].(map[string]any)["download_status"] != "unconfirmed" {
		t.Fatal(body)
	}
	check("pending")
	digest, err := synccore.HashChunk(data)
	if err != nil {
		t.Fatal(err)
	}
	hash := hex.EncodeToString(digest)
	post("completed", hash, 409)
	post("verify", strings.Repeat("0", 64), 422)
	check("pending")
	post("verify", hash, 200)
	check("pending")
	device = "another"
	post("completed", hash, 409)
	device = "phone"
	post("completed", hash, 200)
	get("2-3")
	post("completed", hash, 200)
	post("failed", "", 409)
	check("completed")
	for i, event := range []string{"failed", "cancelled"} {
		id += "x"
		get("0-0")
		post(event, "", 200)
		post("completed", hash, 409)
		var row model.DownloadHistory
		if e.db.Last(&row).Error != nil || row.DownloadStatus != event || row.ID != uint64(i+2) {
			t.Fatal(row)
		}
	}
}
