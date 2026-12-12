# Windows 桌面端签名情况 / App 备案信息

> 更新时间：2026-11-08
> Windows 客户端工程：Tauri + Vue（本目录）。
> 这里同时记录 App 备案要用的 Android APK 签名证书信息。

## Windows 桌面端

- 产物：
  - `src-tauri\target\release\filesync-desktop.exe`
  - `src-tauri\target\release\bundle\nsis\私有云_0.1.22_x64-setup.exe`
- Authenticode 签名：**NotSigned（未签名）**
- `src-tauri/tauri.conf.json` 中没有 Windows 代码签名配置（无 `certificateThumbprint` / `signCommand`）。
- 结论：Windows 桌面端目前没有证书 MD5/公钥；如果要做代码签名，需要另外申请代码签名证书，和 Android keystore 不是同一个东西。

## Android APK 签名证书（App 备案用）

- 包名：`com.sunyuanling.filesync`
- 应用名：云梯
- 当前版本：1.4.3
- 构建产物：`Android\app\build\outputs\apk\release\app-release.apk`
- 证书 DN：`CN=syc_file, OU=, O=, L=, ST=, C=`
- 签名算法：ECDSA P-256（SHA256withECDSA）
- **证书 MD5 指纹**：`19db519c60adc913dc809a3eb35e693f`
- MD5（带冒号）：`19:DB:51:9C:60:AD:C9:13:DC:80:9A:3E:B3:5E:69:3F`
- SHA-1：`872226eceab6f4cfb2986ab2a1161499c93e9ce5`
- SHA-256：`605e49af6dd963c74155922a51f3511e9d1b58a7eaf79e3bd94cd936d728efe2`
- Keystore：`E:\fileSynchronization\key\syc_file.p12`（alias `syc_file`，密码不要写进文档/仓库）

### 公钥（EC P-256，Base64 SPKI）

```
MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEtAPKUEOlH0wYWtRlqdANpO2Z1ls3YrXQCSApKL/Qp9XgSIOM/gvQ03EURvy/YfZu/zGgNMWF9CW+9KCsQPDSyQ==
```

完整公钥（SPKI 十六进制、EC 点十六进制）、旧签名的历史值、备案填写注意事项：
`E:\fileSynchronization\project\Android\APP-SIGNING-CERT.md`

## 注意

- 新包签名与旧包（CN=Sun，MD5 `4b0a04ff5ebcc48dc487ce1d56629f27`）不同，老用户需要卸载重装。
- 阿里云备案“公钥”传统上按 RSA 模数设计；这张是 ECDSA，建议先用备案智能助理上传 APK 自动提取；如果表单不收 EC 公钥，需要改用 RSA 签名证书。
- 不要把 keystore、密码、私钥提交到 git 或发给第三方。
