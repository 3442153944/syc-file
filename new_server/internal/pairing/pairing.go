// Package pairing handles FileSync device proof of possession. Only the local
// console can approve an enrollment. No passwords or private keys cross the wire.
package pairing

import (
	"crypto/ed25519"
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"net/http"
	"strings"
	"sync"
	"time"
	"unicode"

	"github.com/gin-gonic/gin"
	"gorm.io/gorm"
	"gorm.io/gorm/clause"
	"syc-file/internal/model"
	"syc-file/pkg/token"
)

type identity struct {
	ID   uint   `gorm:"primaryKey;autoIncrement:false"`
	Seed string `json:"-"`
}

func (identity) TableName() string { return "pairing_identity" }

type Grant struct {
	ID         string    `gorm:"size:64;primaryKey" json:"id"`
	Session    string    `gorm:"size:64;uniqueIndex" json:"-"`
	UserID     uint      `gorm:"index" json:"-"`
	Username   string    `gorm:"size:64" json:"username"`
	Device     string    `gorm:"size:128" json:"device"`
	Public     string    `gorm:"size:64" json:"-"`
	Code       string    `gorm:"size:16" json:"code"`
	ApprovedAt time.Time `json:"approved_at"`
}

func (Grant) TableName() string { return "pairing_grants" }

type pending struct {
	Grant
	Until time.Time `json:"until"`
}
type challenge struct {
	pending
	Message string
	Pair    bool
}
type Manager struct {
	OnRevoke   func(uint, string)
	db         *gorm.DB
	key        ed25519.PrivateKey
	public     string
	mu         sync.Mutex
	challenges map[string]challenge
	waiting    map[string]pending
	now        func() time.Time
}

func New(db *gorm.DB) (*Manager, error) {
	if err := db.AutoMigrate(&identity{}, &Grant{}); err != nil {
		return nil, err
	}
	var row identity
	err := db.First(&row, 1).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		_, key, e := ed25519.GenerateKey(rand.Reader)
		if e != nil {
			return nil, e
		}
		enc, e := token.SealString(hex.EncodeToString(key.Seed()))
		if e != nil {
			return nil, e
		}
		if e = db.Clauses(clause.OnConflict{DoNothing: true}).Create(&identity{1, enc}).Error; e != nil {
			return nil, e
		}
		err = db.First(&row, 1).Error
	}
	if err != nil {
		return nil, err
	}
	plain, err := token.OpenString(row.Seed)
	if err != nil {
		return nil, err
	}
	seed, err := hex.DecodeString(plain)
	if err != nil || len(seed) != ed25519.SeedSize {
		return nil, errors.New("invalid pairing seed")
	}
	key := ed25519.NewKeyFromSeed(seed)
	return &Manager{db: db, key: key, public: hex.EncodeToString(key.Public().(ed25519.PublicKey)), challenges: map[string]challenge{}, waiting: map[string]pending{}, now: time.Now}, nil
}
func (m *Manager) Register(v *gin.RouterGroup) {
	v.POST("/pair/challenge", m.begin)
	v.POST("/pair/finish", m.finish)
}
func respond(c *gin.Context, code int, msg string, data any) {
	c.Header("Cache-Control", "no-store")
	c.JSON(http.StatusOK, gin.H{"code": code, "message": msg, "data": data})
}
func decode(s string, n int) []byte {
	if len(s) != n*2 || strings.ToLower(s) != s {
		return nil
	}
	b, err := hex.DecodeString(s)
	if err != nil {
		return nil
	}
	return b
}
func valid(s string, n int) bool {
	return len(s) > 0 && len(s) <= n && strings.TrimSpace(s) == s && strings.IndexFunc(s, unicode.IsControl) < 0
}
func (m *Manager) prune() {
	now := m.now()
	for k, v := range m.challenges {
		if !v.Until.After(now) {
			delete(m.challenges, k)
		}
	}
	for k, v := range m.waiting {
		if !v.Until.After(now) {
			delete(m.waiting, k)
		}
	}
}
func (m *Manager) sign(s string) string { return hex.EncodeToString(ed25519.Sign(m.key, []byte(s))) }
func (m *Manager) begin(c *gin.Context) {
	var r struct {
		Username, Device, Public, Nonce string
		Pair                            bool
	}
	c.Request.Body = http.MaxBytesReader(c.Writer, c.Request.Body, 4096)
	if c.ShouldBindJSON(&r) != nil || !valid(r.Username, 64) || !valid(r.Device, 128) || decode(r.Public, 32) == nil || decode(r.Nonce, 32) == nil {
		respond(c, 400, "设备参数无效", nil)
		return
	}
	mode := "login"
	if r.Pair {
		mode = "pair"
	}
	binding := strings.Join([]string{"filesync-pair-v1", m.public, r.Public, r.Username, r.Device}, "\n")
	id := fmt.Sprintf("%x", sha256.Sum256([]byte(binding)))
	nonce := make([]byte, 32)
	if _, err := rand.Read(nonce); err != nil {
		respond(c, 500, "生成挑战失败", nil)
		return
	}
	ticket := hex.EncodeToString(nonce)
	msg := binding + "\n" + mode + "\n" + r.Nonce + "\n" + ticket
	m.mu.Lock()
	m.prune()
	if len(m.challenges) >= 512 {
		m.mu.Unlock()
		respond(c, 429, "请稍后重试", nil)
		return
	}
	m.challenges[ticket] = challenge{pending{Grant{ID: id, Username: r.Username, Device: r.Device, Public: r.Public, Code: strings.ToUpper(id[:12])}, m.now().Add(time.Minute)}, msg, r.Pair}
	m.mu.Unlock()
	respond(c, 200, "ok", gin.H{"public": m.public, "ticket": ticket, "signature": m.sign("server\n" + msg)})
}
func (m *Manager) finish(c *gin.Context) {
	var r struct{ Ticket, Signature string }
	c.Request.Body = http.MaxBytesReader(c.Writer, c.Request.Body, 4096)
	if c.ShouldBindJSON(&r) != nil {
		respond(c, 400, "参数无效", nil)
		return
	}
	m.mu.Lock()
	m.prune()
	ch, ok := m.challenges[r.Ticket]
	delete(m.challenges, r.Ticket)
	m.mu.Unlock()
	if !ok || !ed25519.Verify(decode(ch.Public, 32), []byte("client\n"+ch.Message), decode(r.Signature, 64)) {
		respond(c, 401, "挑战无效或已过期", nil)
		return
	}
	var u model.User
	if m.db.Where("username = ? AND status = 1 AND level > 0", ch.Username).First(&u).Error != nil || u.Username != ch.Username {
		respond(c, 403, "账户不可用", nil)
		return
	}
	var grants []Grant
	if m.db.Where("id = ? AND user_id = ?", ch.ID, u.ID).Find(&grants).Error != nil {
		respond(c, 500, "授权查询失败", nil)
		return
	}
	if len(grants) == 0 {
		if !ch.Pair {
			respond(c, 403, "设备未授权，请重新配对", nil)
			return
		}
		m.mu.Lock()
		if len(m.waiting) >= 128 {
			m.mu.Unlock()
			respond(c, 429, "待处理申请过多", nil)
			return
		}
		ch.UserID = u.ID
		ch.Until = m.now().Add(5 * time.Minute)
		m.waiting[ch.ID] = ch.pending
		m.mu.Unlock()
		respond(c, 202, "请在服务器控制台核对配对码", gin.H{"code": ch.Code, "signature": m.sign("pending\n" + ch.Message)})
		return
	}
	email := ""
	if u.Email != nil {
		email = *u.Email
	}
	jwt, err := token.GeneratePaired(int64(u.ID), u.Username, email, []string{u.Role}, ch.Device, u.Level, m.now().Add(30*time.Minute), grants[0].Session)
	if err != nil {
		respond(c, 500, "签发失败", nil)
		return
	}
	respond(c, 200, "ok", gin.H{"token": jwt, "user": u, "signature": m.sign("session\n" + ch.Message + "\n" + jwt)})
}
func (m *Manager) Active(id string, uid int64, device string) bool {
	var g Grant
	enabled := m.db.Model(&model.User{}).Select("id").Where("id = ? AND status = 1 AND level > 0", uid)
	return m.db.Where("session = ? AND user_id IN (?)", id, enabled).First(&g).Error == nil && g.Device == device
}

// Console is reachable only through authenticated local IPC.
func (m *Manager) Console(action, id string) (any, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	m.prune()
	switch action {
	case "approve", "reject":
		p, ok := m.waiting[id]
		if !ok {
			return nil, errors.New("申请不存在或已过期")
		}
		if action == "approve" {
			var account model.User
			if err := m.db.Where("id = ? AND status = 1 AND level > 0", p.UserID).First(&account).Error; err != nil || account.Username != p.Username {
				return nil, errors.New("账户不可用")
			}
			session := make([]byte, 32)
			if _, err := rand.Read(session); err != nil {
				return nil, err
			}
			p.Session = hex.EncodeToString(session)
			p.ApprovedAt = m.now()
			if err := m.db.Create(&p.Grant).Error; err != nil {
				return nil, err
			}
		}
		delete(m.waiting, id)
	case "revoke":
		if !valid(id, 64) {
			return nil, errors.New("无效授权")
		}
		var grant Grant
		if err := m.db.First(&grant, "id = ?", id).Error; err != nil {
			return nil, err
		}
		if err := m.db.Where("session = ?", grant.Session).Delete(&Grant{}).Error; err != nil {
			return nil, err
		}
		delete(m.waiting, id)
		if m.OnRevoke != nil {
			m.OnRevoke(grant.UserID, grant.Session)
		}
	case "list":
	default:
		return nil, errors.New("不支持的操作")
	}
	var approved []Grant
	if err := m.db.Order("approved_at desc").Find(&approved).Error; err != nil {
		return nil, err
	}
	requests := make([]pending, 0, len(m.waiting))
	for _, p := range m.waiting {
		requests = append(requests, p)
	}
	return gin.H{"pending": requests, "approved": approved}, nil
}
