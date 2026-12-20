package pairing

import (
	"bytes"
	"crypto/ed25519"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"github.com/gin-gonic/gin"
	"github.com/glebarez/sqlite"
	"gorm.io/gorm"
	"net/http/httptest"
	"strings"
	"syc-file/internal/model"
	"syc-file/pkg/token"
	"testing"
	"time"
)

func TestPairing(t *testing.T) {
	db, e := gorm.Open(sqlite.Open(":memory:"))
	if e != nil {
		t.Fatal(e)
	}
	sqlDB, _ := db.DB()
	sqlDB.SetMaxOpenConns(1)
	defer sqlDB.Close()
	if e = db.AutoMigrate(&model.User{}); e != nil {
		t.Fatal(e)
	}
	if e = db.Create(&model.User{Username: "dev", Level: 1, Status: 1}).Error; e != nil {
		t.Fatal(e)
	}
	if e = token.InitSecret(db, false); e != nil {
		t.Fatal(e)
	}
	m, e := New(db)
	if e != nil {
		t.Fatal(e)
	}
	again, e := New(db)
	if e != nil || again.public != m.public {
		t.Fatal("identity changed", e)
	}
	token.SetPairingCheck(m.Active)
	defer token.SetPairingCheck(nil)
	now := time.Now()
	m.now = func() time.Time { return now }
	router := gin.New()
	m.Register(router.Group("/v1"))
	post := func(path string, params any, want int) map[string]any {
		t.Helper()
		body, _ := json.Marshal(params)
		w := httptest.NewRecorder()
		router.ServeHTTP(w, httptest.NewRequest("POST", "/v1/pair/"+path, bytes.NewReader(body)))
		var resp struct {
			Code int
			Data map[string]any
		}
		if json.Unmarshal(w.Body.Bytes(), &resp) != nil || resp.Code != want {
			t.Fatalf("%s: code %d, want %d", path, resp.Code, want)
		}
		return resp.Data
	}
	pub, priv, _ := ed25519.GenerateKey(rand.Reader)
	start := func(pair bool) map[string]string {
		nonce := strings.Repeat("b", 64)
		p := hex.EncodeToString(pub)
		data := post("challenge", gin.H{"username": "dev", "device": "test", "nonce": nonce, "public": p, "pair": pair}, 200)
		ticket := data["ticket"].(string)
		mode := "login"
		if pair {
			mode = "pair"
		}
		msg := strings.Join([]string{"filesync-pair-v1", m.public, p, "dev", "test", mode, nonce, ticket}, "\n")
		if !ed25519.Verify(decode(m.public, 32), []byte("server\n"+msg), decode(data["signature"].(string), 64)) {
			t.Fatal("invalid server proof")
		}
		return map[string]string{"ticket": ticket, "signature": hex.EncodeToString(ed25519.Sign(priv, []byte("client\n"+msg)))}
	}
	bad := start(true)
	bad["signature"] = strings.Repeat("0", 128)
	post("finish", bad, 401)
	expired := start(true)
	now = now.Add(time.Minute)
	post("finish", expired, 401)
	post("finish", start(false), 403)
	if len(m.waiting) != 0 {
		t.Fatal("passive login registered")
	}
	r := start(true)
	post("finish", r, 202)
	post("finish", r, 401)
	var id string
	for k := range m.waiting {
		id = k
	}
	approve := func() {
		if _, e = m.Console("approve", id); e != nil {
			t.Fatal(e)
		}
	}
	approve()
	r = start(false)
	jwt := post("finish", r, 200)["token"].(string)
	post("finish", r, 401)
	if _, e = token.ParseToken(jwt); e != nil {
		t.Fatal(e)
	}
	closed := false
	m.OnRevoke = func(uid uint, session string) { closed = uid != 0 && session != "" }
	if _, e = m.Console("revoke", id); e != nil {
		t.Fatal(e)
	}
	if _, e = token.ParseToken(jwt); e == nil {
		t.Fatal("revoked token accepted")
	}
	if !closed {
		t.Fatal("revoke did not notify live connections")
	}
	post("finish", start(true), 202)
	approve()
	if _, e = token.ParseToken(jwt); e == nil {
		t.Fatal("revoked token revived")
	}
	fresh := post("finish", start(false), 200)["token"].(string)
	if e = db.Model(&model.User{}).Where("username = ?", "dev").Update("status", 0).Error; e != nil {
		t.Fatal(e)
	}
	post("finish", start(false), 403)
	if _, e = token.ParseToken(fresh); e == nil {
		t.Fatal("disabled account still has access")
	}
}
