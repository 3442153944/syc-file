# App 备案 · 签名证书信息

> 更新时间：2026-11-08
> 用途：阿里云 App 备案「安卓平台」特征信息填写（包名 / 公钥 / 证书 MD5 指纹）。
> 注意：这里记录的是 **APK 签名证书**，不是网站 HTTPS/TLS 证书，两者不要混用。

## 当前签名（新包使用这张）

| 项目 | 值 |
|---|---|
| 软件包名称 | `com.sunyuanling.filesync` |
| 应用名 | 云梯 |
| 当前版本 | 1.4.3（`Android/app/build.gradle.kts`） |
| 分发/构建产物 | `Android\app\build\outputs\apk\release\app-release.apk` |
| 签名证书 DN | `CN=syc_file, OU=, O=, L=, ST=, C=` |
| 签名算法 | ECDSA P-256（SHA256withECDSA），APK Signature Scheme v2 |
| 证书有效期 | 2026-10-03 → 2056-09-25 |
| 证书 MD5 指纹 | `19db519c60adc913dc809a3eb35e693f` |
| MD5（带冒号） | `19:DB:51:9C:60:AD:C9:13:DC:80:9A:3E:B3:5E:69:3F` |
| SHA-1 | `872226eceab6f4cfb2986ab2a1161499c93e9ce5` |
| SHA-256 | `605e49af6dd963c74155922a51f3511e9d1b58a7eaf79e3bd94cd936d728efe2` |
| 密钥库（keystore） | `E:\fileSynchronization\key\syc_file.p12`（alias `syc_file`，密码不写进仓库） |

### 公钥（EC，P-256）

x509 SubjectPublicKeyInfo（Base64）：

```
MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEtAPKUEOlH0wYWtRlqdANpO2Z1ls3YrXQCSApKL/Qp9XgSIOM/gvQ03EURvy/YfZu/zGgNMWF9CW+9KCsQPDSyQ==
```

x509 SubjectPublicKeyInfo（十六进制）：

```
3059301306072a8648ce3d020106082a8648ce3d03010703420004b403ca5043a51f4c185ad465a9d00da4ed99d65b3762b5d009202928bfd0a7d5e048838cfe0bd0d3711446fcbf61f66eff31a034c585f425bef4a0ac40f0d2c9
```

EC 未压缩点（04 + X + Y，十六进制）：

```
04b403ca5043a51f4c185ad465a9d00da4ed99d65b3762b5d009202928bfd0a7d5e048838cfe0bd0d3711446fcbf61f66eff31a034c585f425bef4a0ac40f0d2c9
```

**备案填写注意**：阿里云“公钥”字段传统上是按 **RSA 模数**设计的，而这张是 **ECDSA 证书，没有 RSA 模数**。建议：

1. 先用阿里云 [备案智能助理](https://beian.aliyun.com/assistant) 上传 `app-release.apk`，让它自动提取包名、公钥、MD5；
2. 如果表单必须填数字/十六进制且不收 EC 公钥，就改用一张 **RSA 2048 签名证书**重新签名（需要重新备案并让用户重装）；不要混用 RSA/ECDSA。

## 构建

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File E:\fileSynchronization\project\Android\build.ps1
```

- 默认任务：`:app:assembleRelease`
- 签名配置：`Android/keystore.properties`（本地、已 gitignore）
- 构建完自动执行 `apksigner verify --print-certs`，校验 MD5 必须是 `19db519c60adc913dc809a3eb35e693f`
- 调试包：`-Tasks ':app:assembleDebug'`

## 旧签名（仅历史包，不再用于新构建）

| 项目 | 值 |
|---|---|
| 证书 DN | `O=person, OU=person, CN=Sun` |
| 证书 MD5 | `4b0a04ff5ebcc48dc487ce1d56629f27` |
| SHA-1 | `c3b3ca455f7750fa5aec4f79b3893c3fc8184b20` |
| SHA-256 | `8b6d5e1123bcf9d1aafd71348e4471857f0bfeae36eb96f6f25762df6475e7d8` |
| 使用位置 | `F:\apks\app-release.apk`（1.3.2）等旧包 |

新包和旧包签名不同，**旧用户必须卸载重装**才能安装新包；App 备案请使用上面的新证书值。

## Windows 桌面端

- Tauri 产物 `filesync-desktop.exe` / `私有云_0.1.22_x64-setup.exe` 当前 **NotSigned**，没有 Authenticode 证书；
- 阿里云 App 备案“安卓平台”只需要 Android 信息；Windows 客户端如果要做代码签名，需要另外申请代码签名证书。

## 注意

- 更换签名证书/使用 debug 包，MD5、公钥都会变；发版必须固定用同一个 keystore。
- 不要把 keystore 文件、密码、私钥提交到 git 或发给第三方；备案只提供公开信息即可。
