package sync

import (
	"encoding/json"
	"github.com/gin-gonic/gin"
	"github.com/glebarez/sqlite"
	"gorm.io/gorm"
	"net/http/httptest"
	"strings"
	"syc-file/internal/model"
	"syc-file/pkg/token"
	"testing"
)

func TestOfflineConflictReceipt(t *testing.T) {
	db, err := gorm.Open(sqlite.Open(":memory:"))
	if err != nil {
		t.Fatal(err)
	}
	conn, _ := db.DB()
	defer conn.Close()
	if err = db.AutoMigrate(&model.SyncConflict{}); err != nil {
		t.Fatal(err)
	}
	action := "keep_local"
	if err = db.Create(&model.SyncConflict{ID: 45, UserID: 1, DeviceID: "phone", Status: "resolved", Resolution: &action}).Error; err != nil {
		t.Fatal(err)
	}
	for _, tc := range []struct {
		user           int64
		device, header string
		ok             bool
	}{{1, "phone", "phone", true}, {2, "phone", "phone", false}, {1, "tablet", "tablet", false}, {1, "tablet", "phone", false}} {
		r := gin.New()
		r.Use(func(c *gin.Context) { c.Set("UserInfo", &token.Claims{UserID: tc.user, DeviceID: tc.device}) })
		RegisterSyncRouter(r.Group("/v1"), &Engine{db: db})
		w := httptest.NewRecorder()
		req := httptest.NewRequest("GET", "/v1/sync/conflicts/45", nil)
		req.Header.Set("Device-Id", tc.header)
		r.ServeHTTP(w, req)
		var res struct {
			Code int
			Data struct{ Resolution string }
		}
		if json.Unmarshal(w.Body.Bytes(), &res) != nil || (res.Code == 200) != tc.ok || (res.Data.Resolution == action) != tc.ok {
			t.Fatalf("receipt %v: %s", tc, w.Body.String())
		}
	}
}

// 验证自动合并回执只允许源设备提交，并对断线重发保持幂等。
func TestConflictApplied(t *testing.T) {
	db, err := gorm.Open(sqlite.Open(":memory:"), &gorm.Config{})
	if err != nil {
		t.Fatal(err)
	}
	conn, _ := db.DB()
	defer conn.Close()
	if err = db.AutoMigrate(&model.SyncConflict{}, &model.File{}); err != nil {
		t.Fatal(err)
	}
	hash := strings.Repeat("a", 64)
	if err = db.Create(&model.File{ID: 1, UserID: 1, FileHash: &hash}).Error; err != nil {
		t.Fatal(err)
	}
	if err = db.Create(&model.SyncConflict{ID: 2, UserID: 1, DeviceID: "phone", FileID: 1, Status: "pending"}).Error; err != nil {
		t.Fatal(err)
	}
	for _, tc := range []struct {
		device, hash, action string
		want                 bool
	}{
		{"other", hash, "merged", false}, {"phone", strings.Repeat("b", 64), "merged", false},
		{"phone", hash, "keep_local", false}, {"phone", hash, "merged", true}, {"phone", hash, "merged", true},
		{"phone", hash, "accept_server", false},
	} {
		r := gin.New()
		r.Use(func(c *gin.Context) { c.Set("UserInfo", &token.Claims{UserID: 1, DeviceID: tc.device}) })
		RegisterSyncRouter(r.Group("/v1"), &Engine{db: db})
		body, _ := json.Marshal(gin.H{"resolution": tc.action, "file_hash": tc.hash})
		req := httptest.NewRequest("POST", "/v1/sync/conflicts/2/applied", strings.NewReader(string(body)))
		req.Header.Set("Device-Id", tc.device)
		w := httptest.NewRecorder()
		r.ServeHTTP(w, req)
		var res struct{ Code int }
		if json.Unmarshal(w.Body.Bytes(), &res) != nil || (res.Code == 200) != tc.want {
			t.Fatalf("%v: %s", tc, w.Body.String())
		}
	}
	var saved model.SyncConflict
	if db.First(&saved, 2).Error != nil || saved.Status != "resolved" || saved.AppliedAt == nil || derefStr(saved.AppliedHash) != hash {
		t.Fatal("缺少完成回执")
	}
}
