package update

import (
	"bytes"
	"encoding/json"
	"fmt"
	"github.com/gin-gonic/gin"
	"github.com/glebarez/sqlite"
	"gorm.io/gorm"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"syc-file/config"
	"syc-file/internal/model"
	"syc-file/pkg/token"
	"testing"
)

func fixture(t *testing.T) (*gorm.DB, *gin.Engine) {
	t.Helper()
	gin.SetMode(gin.TestMode)
	db, err := gorm.Open(sqlite.Open(":memory:"), &gorm.Config{})
	if err != nil {
		t.Fatal(err)
	}
	sqlDB, _ := db.DB()
	sqlDB.SetMaxOpenConns(1)
	t.Cleanup(func() { sqlDB.Close() })
	if err = db.AutoMigrate(&model.AppRelease{}); err != nil {
		t.Fatal(err)
	}
	r := gin.New()
	r.Use(func(c *gin.Context) { c.Set("UserInfo", &token.Claims{UserID: 1, Roles: []string{"admin"}}); c.Next() })
	h := NewAPIHandler(db)
	r.GET("/check", h.Check)
	r.GET("/latest", h.Latest)
	r.GET("/releases", h.ListReleases)
	r.PUT("/releases/:id", h.UpdateRelease)
	r.GET("/package/:id", h.DownloadPackage)
	r.POST("/publish", h.Publish)
	return db, r
}

func TestStableVersionAndTargetValidation(t *testing.T) {
	if code, e := validateTarget("windows", "x86_64", "slint-nsis", "1.2.3", "setup.exe"); e != nil || code != 10203 {
		t.Fatal(code, e)
	}
	if _, err := validateTarget("linux", "aarch64", "slint-deb", "1.2.3", "client.deb"); err != nil {
		t.Fatal(err)
	}
	for _, target := range []struct{ p, a, b, v, n string }{
		{"windows", "x86_64", "nsis", "1.2.3", "setup.exe"},
		{"linux", "aarch64", "deb", "1.2.3", "x.deb"},
		{"linux", "aarch64", "appimage", "1.2.3", "x.appimage"},
		{"windows", "x86_64", "deb", "1.2.3", "x.deb"},
		{"linux", "x86_64", "nsis", "1.2.3", "x.exe"},
		{"windows", "x86_64", "slint-nsis", "1.100.0", "x.exe"},
		{"windows", "x86_64", "slint-nsis", "01.2.3", "x.exe"},
		{"windows", "x86_64", "slint-nsis", "1.2.3-beta", "x.exe"},
	} {
		if _, e := validateTarget(target.p, target.a, target.b, target.v, target.n); e == nil {
			t.Fatalf("accepted invalid %+v", target)
		}
	}
	if _, e := validateTarget("android", "", "", "custom-version", "app.apk"); e != nil {
		t.Fatal("android compatibility", e)
	}
}
func TestCheckSelectsExactTargetAndSkipsCurrentVersion(t *testing.T) {
	db, r := fixture(t)
	for _, rel := range []model.AppRelease{
		{Platform: "windows", Arch: "x86_64", BundleType: "slint-nsis", VersionCode: 101, VersionName: "0.1.1", Enabled: true, Signature: "signed", Mandatory: true},
		{Platform: "windows", Arch: "aarch64", BundleType: "slint-nsis", VersionCode: 99999, VersionName: "9.99.99", Enabled: true},
		{Platform: "linux", Arch: "x86_64", BundleType: "slint-deb", VersionCode: 99999, VersionName: "9.99.99", Enabled: true},
		{Platform: "windows", Arch: "x86_64", BundleType: "slint-nsis", VersionCode: 102, VersionName: "0.1.2", Enabled: false},
	} {
		if e := db.Create(&rel).Error; e != nil {
			t.Fatal(e)
		}
	}
	url := "/check?platform=windows&arch=x86_64&bundle_type=slint-nsis&version_code=100"
	w := httptest.NewRecorder()
	r.ServeHTTP(w, httptest.NewRequest("GET", url, nil))
	if w.Code != 200 || !strings.Contains(w.Body.String(), `"version_name":"0.1.1"`) || !strings.Contains(w.Body.String(), `"mandatory":true`) {
		t.Fatal(w.Code, w.Body)
	}
	w = httptest.NewRecorder()
	r.ServeHTTP(w, httptest.NewRequest("GET", strings.Replace(url, "version_code=100", "version_code=101", 1), nil))
	if !strings.Contains(w.Body.String(), `"has_update":false`) {
		t.Fatal(w.Code, w.Body)
	}
}
func TestAndroidCheckStillIgnoresDesktopArchitectures(t *testing.T) {
	db, r := fixture(t)
	db.Create(&model.AppRelease{Platform: "android", VersionCode: 10301, VersionName: "1.3.1", Enabled: true})
	db.Create(&model.AppRelease{Platform: "windows", Arch: "x86_64", BundleType: "nsis", VersionCode: 99999, VersionName: "9.99.99", Enabled: true})
	w := httptest.NewRecorder()
	r.ServeHTTP(w, httptest.NewRequest("GET", "/check?platform=android&version_code=10300", nil))
	if !bytes.Contains(w.Body.Bytes(), []byte("\"version_name\":\"1.3.1\"")) {
		t.Fatal(fmt.Sprint(w.Body))
	}
}

func TestSameVersionDifferentTargetsDoNotOverwrite(t *testing.T) {
	db, r := fixture(t)
	old := config.Conf.File.AllowedPaths
	dir := t.TempDir()
	config.Conf.File.AllowedPaths = []string{dir}
	t.Cleanup(func() { config.Conf.File.AllowedPaths = old })
	content := []byte("x")
	if err := os.WriteFile(filepath.Join(dir, "setup.exe"), content, 0600); err != nil { t.Fatal(err) }
	for _, arch := range []string{"x86_64", "aarch64", "x86_64"} {
		// 签名原样入库，服务端不校验签名内容或格式。
		payload := map[string]interface{}{"platform": "windows", "arch": arch, "bundle_type": "slint-nsis", "signature": "opaque-signature", "version_code": 101, "version_name": "0.1.1", "file_path": filepath.Join(dir, "setup.exe"), "file_name": "setup.exe", "file_size": 1, "file_hash": strings.Repeat("a", 64), "enabled": false}
		body, _ := json.Marshal(payload)
		req := httptest.NewRequest("POST", "/publish", bytes.NewReader(body))
		req.Header.Set("Content-Type", "application/json")
		w := httptest.NewRecorder()
		r.ServeHTTP(w, req)
		if !strings.Contains(w.Body.String(), "\"code\":200") {
			t.Fatal(w.Body)
		}
	}
	var count int64
	db.Model(&model.AppRelease{}).Count(&count)
	if count != 2 {
		t.Fatalf("expected 2 target rows, got %d", count)
	}
}

func TestLegacyReleasesAreHiddenAndUnchanged(t *testing.T) {
	db, r := fixture(t)
	old := model.AppRelease{Platform: "windows", Arch: "x86_64", BundleType: "nsis", VersionCode: 9999, VersionName: "legacy", Enabled: true}
	if err := db.Create(&old).Error; err != nil { t.Fatal(err) }
	target := "?platform=windows&arch=x86_64&bundle_type=nsis"
	for _, path := range []string{"/check" + target, "/latest" + target, "/releases", "/desktop" + target + "&version=0.1.0"} {
		w := httptest.NewRecorder()
		r.ServeHTTP(w, httptest.NewRequest("GET", path, nil))
		if strings.Contains(w.Body.String(), "legacy") || strings.Contains(w.Body.String(), `"has_update":true`) {
			t.Fatalf("旧版本不应下发：%s %s", path, w.Body)
		}
	}
	w := httptest.NewRecorder()
	r.ServeHTTP(w, httptest.NewRequest("PUT", fmt.Sprintf("/releases/%d", old.ID), strings.NewReader(`{"enabled":false}`)))
	if !strings.Contains(w.Body.String(), `"code":404`) { t.Fatal(w.Body) }
	var stored model.AppRelease
	if err := db.First(&stored, old.ID).Error; err != nil || !stored.Enabled { t.Fatal(err, stored.Enabled) }
}
