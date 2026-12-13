package file

import (
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"testing"

	"github.com/gin-gonic/gin"
	"syc-file/config"
	"syc-file/pkg/token"
)

func TestPreviewDownload(t *testing.T) {
	root := t.TempDir()
	old := config.Conf.File.AllowedPaths
	config.Conf.File.AllowedPaths = []string{root}
	t.Cleanup(func() { config.Conf.File.AllowedPaths = old })
	if err := os.WriteFile(filepath.Join(root, "test.mp4"), []byte("0123456789"), 0600); err != nil {
		t.Fatal(err)
	}
	// 不提供历史数据库。任何误入下载记录分支的请求都会使测试失败。
	handler := HandlerFuncDownload(nil, nil)
	for _, tc := range []struct {
		name, dir, span string
		code            int
		body            string
	}{
		{"anonymous", root, "", 401, ""},
		{"denied", t.TempDir(), "bytes=0-2", 403, ""},
		{"full", root, "", 200, "0123456789"},
		{"seek", root, "bytes=3-6", 206, "3456"},
		{"suffix", root, "bytes=-2", 206, "89"},
		{"invalid", root, "bytes=20-", 416, ""},
	} {
		t.Run(tc.name, func(t *testing.T) {
			w := httptest.NewRecorder()
			c, _ := gin.CreateTestContext(w)
			if tc.name != "anonymous" {
				c.Set("UserInfo", &token.Claims{UserID: 7})
			}
			c.Request = httptest.NewRequest("GET", "/v1/file/download?preview=1&name=test.mp4&path="+url.QueryEscape(tc.dir), nil)
			c.Request.Header.Set("Range", tc.span)
			handler(c)
			if w.Code != tc.code || w.Header().Get("X-History-ID") != "" || (tc.code < 300 && w.Body.String() != tc.body) {
				t.Fatalf("status %d headers %v body %q", w.Code, w.Header(), w.Body.String())
			}
		})
	}
}
