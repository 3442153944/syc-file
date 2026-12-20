package update

import (
	"bytes"
	"crypto/ed25519"
	"encoding/base64"
	"errors"
	"io"
	"os"
	"path/filepath"
	"strings"

	"golang.org/x/crypto/blake2b"
	"syc-file/config"
	"syc-file/internal/model"
)

// 发布服务只需要公钥。先检查用户上传的签名信封，再验文件和绑定目标的可信注释。
func verifyDesktopRelease(rel *model.AppRelease) error {
	if rel.Platform == "android" {
		return nil
	}
	code, err := validateTarget(rel.Platform, rel.Arch, rel.BundleType, rel.VersionName, rel.Signature, rel.FileName)
	if err != nil || code != rel.VersionCode {
		return errors.New("安装包签名目标或版本错误")
	}
	doc, err := base64.StdEncoding.DecodeString(strings.TrimSpace(os.Getenv("FILESYNC_UPDATE_PUBLIC_KEY")))
	pubLines := strings.Split(strings.TrimSpace(string(doc)), "\n")
	if err != nil || len(pubLines) != 2 {
		return errors.New("服务端未配置有效的 FILESYNC_UPDATE_PUBLIC_KEY")
	}
	pub, err := base64.StdEncoding.DecodeString(strings.TrimSpace(pubLines[1]))
	if err != nil || len(pub) != 42 || (string(pub[:2]) != "Ed" && string(pub[:2]) != "ED") {
		return errors.New("更新公钥格式错误")
	}
	// validateTarget 已检查四行格式、签名长度和预哈希算法。
	raw, _ := base64.StdEncoding.DecodeString(strings.TrimSpace(rel.Signature))
	lines := strings.Split(strings.ReplaceAll(strings.TrimSpace(string(raw)), "\r\n", "\n"), "\n")
	sig, _ := base64.StdEncoding.DecodeString(lines[1])
	global, _ := base64.StdEncoding.DecodeString(lines[3])
	comment := strings.TrimPrefix(lines[2], "trusted comment: ")
	key := ed25519.PublicKey(pub[10:])
	if !bytes.Equal(pub[2:10], sig[2:10]) || !ed25519.Verify(key, append(sig[10:], comment...), global) {
		return errors.New("签名公钥或可信发布信息不匹配")
	}
	real, err := filepath.EvalSymlinks(rel.FilePath)
	if err != nil || !config.Live().IsPathAllowed(real) {
		return errors.New("安装包不存在或不在允许目录内")
	}
	f, err := os.Open(real)
	if err != nil {
		return errors.New("无法打开安装包")
	}
	defer f.Close()
	info, err := f.Stat()
	if err != nil || !info.Mode().IsRegular() || info.Size() != rel.FileSize || info.Size() <= 0 {
		return errors.New("安装包大小与上传回执不一致")
	}
	digest, _ := blake2b.New512(nil)
	if n, err := io.Copy(digest, f); err != nil || n != rel.FileSize || !ed25519.Verify(key, digest.Sum(nil), sig[10:]) {
		return errors.New("安装包签名校验失败，请检查安装包和配套签名")
	}
	return nil
}
