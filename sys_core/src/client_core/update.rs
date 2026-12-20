//! 原生桌面更新。检查结果固定节点，下载与安装均校验大小和 BLAKE3 哈希。

use super::api::{client::ApiClient, routes};
use serde::Deserialize;
use std::{collections::HashMap, fs::File, io::Read, path::{Path, PathBuf}};
use tokio::io::AsyncWriteExt;

#[derive(Clone, Deserialize)]
pub struct Release {
    pub id: u64,
    pub platform: String,
    pub arch: String,
    pub bundle_type: String,
    pub version_code: u64,
    pub version_name: String,
    pub file_name: String,
    pub file_size: u64,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub mandatory: bool,
    #[serde(default)]
    min_version_code: u64,
    enabled: bool,
    file_hash: String,
    #[serde(skip)]
    origin: String,
    #[serde(skip)]
    current: u64,
}

#[derive(Deserialize)]
struct Check {
    has_update: bool,
    #[serde(default)]
    mandatory: bool,
    release: Option<Release>,
}

pub fn version_code(version: &str) -> Option<u64> {
    fn number(part: &str) -> Option<u64> {
        if (part.len() > 1 && part.starts_with('0')) || !part.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        part.parse().ok()
    }
    let mut parts = version.split('.');
    let major = number(parts.next()?)?;
    let minor = number(parts.next()?)?;
    let patch = number(parts.next()?)?;
    if parts.next().is_some() || major > 900_000_000_000_000 || minor > 99 || patch > 99 {
        return None;
    }
    Some(major * 10_000 + minor * 100 + patch)
}

/// 平台、架构、安装包类型与服务端发布请求完全一致。
pub fn target() -> Result<(&'static str, &'static str, &'static str), String> {
    let platform = std::env::consts::OS;
    let arch = match std::env::consts::ARCH {
        "x86" => "i686",
        s @ ("x86_64" | "aarch64") => s,
        _ => return Err("当前架构不支持自动更新".into()),
    };
    let bundle = match platform {
        "windows" => "slint-nsis",
        "linux" => "slint-deb",
        _ => return Err("当前系统不支持自动更新".into()),
    };
    Ok((platform, arch, bundle))
}

impl Release {
    fn validate(&self) -> Result<(), String> {
        if (self.platform.as_str(), self.arch.as_str(), self.bundle_type.as_str()) != target()? {
            return Err("安装包与当前客户端、平台或架构不匹配".into());
        }
        if !self.enabled || self.id == 0 || self.file_size == 0 || self.version_code <= self.current
            || version_code(&self.version_name) != Some(self.version_code)
        {
            return Err("发布版本、状态或安装包大小无效".into());
        }
        if self.file_name.contains(['/', '\\']) || !self.file_name.to_ascii_lowercase().ends_with(self.suffix()) {
            return Err("安装包文件名与平台不匹配".into());
        }
        blake3::Hash::from_hex(&self.file_hash).map_err(|_| "缺少有效的 BLAKE3 文件哈希")?;
        Ok(())
    }

    fn suffix(&self) -> &'static str {
        if self.platform == "windows" { ".exe" } else { ".deb" }
    }
}

pub async fn check(client: &ApiClient, current: &str) -> Result<Option<Release>, String> {
    let code = version_code(current).ok_or("当前版本不符合 x.y.z 规则")?;
    let (platform, arch, bundle) = target()?;
    let query = HashMap::from([
        ("version_code", code.to_string()), ("platform", platform.to_owned()),
        ("arch", arch.to_owned()), ("bundle_type", bundle.to_owned()),
    ]);
    let response = client.update_channel()?.get::<Check>(routes::UPDATE_CHECK, Some(&query)).await?;
    if !response.is_ok() { return Err(response.message); }
    let data = response.data.ok_or("更新检查未返回数据")?;
    if !data.has_update { return Ok(None); }
    let mut release = data.release.ok_or("更新缺少发布信息")?;
    release.current = code;
    release.origin = client.server_url().to_owned();
    release.mandatory |= data.mandatory || code < release.min_version_code;
    release.validate()?;
    Ok(Some(release))
}

/// 未交给安装器的文件随句柄销毁，包括下载取消、校验失败和退出登录。
pub struct Package {
    path: tempfile::TempPath,
    release: Release,
}

impl Package {
    pub fn path(&self) -> &Path { self.path.as_ref() }

    pub fn matches(&self, release: &Release) -> bool {
        self.release.id == release.id && self.release.version_code == release.version_code
            && self.release.file_size == release.file_size
            && self.release.file_hash.eq_ignore_ascii_case(&release.file_hash)
    }

    pub fn persist(self) -> Result<PathBuf, String> {
        self.path.keep().map_err(|_| "无法保留已校验的安装包".into())
    }
}

pub async fn download(
    client: &ApiClient,
    release: &Release,
    progress: impl Fn(u64, u64) + Send,
) -> Result<Package, String> {
    release.validate()?;
    if release.origin != client.server_url() { return Err("更新节点已切换，请重新检查版本".into()); }
    let mut response = client.download_update(release.id).await?;
    if response.content_length().is_some_and(|len| len != release.file_size) {
        return Err("安装包长度与发布信息不符".into());
    }
    let (file, path) = tempfile::Builder::new().prefix("filesync-native-").suffix(release.suffix())
        .tempfile().map_err(|_| "无法创建临时安装包")?.into_parts();
    let mut file = tokio::fs::File::from_std(file);
    let mut received = 0_u64;
    let mut hash = blake3::Hasher::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "更新包传输中断")? {
        if chunk.len() as u64 > release.file_size - received { return Err("更新包超出声明长度".into()); }
        file.write_all(&chunk).await.map_err(|_| "更新包写入失败")?;
        hash.update(&chunk);
        received += chunk.len() as u64;
        progress(received, release.file_size);
    }
    file.flush().await.map_err(|_| "更新包写入失败")?;
    drop(file);
    if received != release.file_size || !hash.finalize().to_hex().as_str().eq_ignore_ascii_case(&release.file_hash) {
        return Err("更新包长度或文件哈希不符".into());
    }
    // 从落盘文件重新读取并校验哈希，避免只验证网络缓冲区。
    let package = Package { path, release: release.clone() };
    tokio::task::spawn_blocking(move || {
        verify(&package)?;
        Ok(package)
    }).await.map_err(|_| "更新包校验任务中断")?
}

pub fn verify(package: &Package) -> Result<(), String> {
    verify_file(package.path(), &package.release)
}

pub fn verify_file(path: &Path, release: &Release) -> Result<(), String> {
    release.validate()?;
    let ext = if release.platform == "windows" { "exe" } else { "deb" };
    if !path.extension().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case(ext)) {
        return Err("安装包路径或文件类型无效".into());
    }
    let (size, hash) = file_hash(path)?;
    if size != release.file_size || !hash.eq_ignore_ascii_case(&release.file_hash) {
        return Err("安装包已变化，请重新下载".into());
    }
    Ok(())
}

/// 计算本地文件大小与 BLAKE3 哈希，供发布上传前后核对同一文件。
pub fn file_hash(path: &Path) -> Result<(u64, String), String> {
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err("安装包路径或文件类型无效".into());
    }
    let mut file = File::open(path).map_err(|_| "无法读取安装包")?;
    let mut buf = vec![0; 256 * 1024];
    let mut size = 0;
    let mut hash = blake3::Hasher::new();
    loop {
        let n = file.read(&mut buf).map_err(|_| "安装包读取中断")?;
        if n == 0 { break; }
        size += n as u64;
        hash.update(&buf[..n]);
    }
    if size == 0 { return Err("安装包为空".into()); }
    Ok((size, hash.finalize().to_hex().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_version_codes_follow_publish_rules() {
        assert_eq!(version_code("1.2.3"), Some(10203));
        for invalid in ["01.2.3", "1.2.3-dev", "1.100.0", "+1.2.3", "1.2"] {
            assert_eq!(version_code(invalid), None);
        }
    }
}
