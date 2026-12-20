//! 只接受原生桌面发布流水线生成的预哈希签名。trusted comment 由 minisign 一并签名。
use base64::{engine::general_purpose::STANDARD, Engine};
use minisign_verify::{PublicKey, Signature};
use std::{fs::File, io::Read, path::Path};

fn document(encoded: &str) -> Result<String, String> {
    let bytes = STANDARD.decode(encoded.trim()).map_err(|_| "签名材料不是标准 Base64")?;
    String::from_utf8(bytes).map_err(|_| "签名材料不是有效文本".into())
}

pub(super) fn key(public_key: &str) -> Result<PublicKey, String> {
    PublicKey::decode(&document(public_key)?).map_err(|_| "内置更新验证公钥无效".into())
}

pub(super) fn parse(
    encoded: &str,
    platform: &str,
    arch: &str,
    bundle: &str,
    version: &str,
) -> Result<Signature, String> {
    if !matches!((platform, bundle), ("windows", "slint-nsis") | ("linux", "slint-deb"))
        || !matches!(arch, "x86_64" | "aarch64" | "i686")
        || super::version_code(version).is_none()
    {
        return Err("原生桌面安装包目标或版本无效".into());
    }
    if encoded.len() > 16_384 { return Err("签名格式无效".into()); }
    let text = document(encoded)?;
    if text.lines().count() != 4 { return Err("签名文件应包含四行".into()); }
    let signature = Signature::decode(&text).map_err(|_| "无法解析更新签名")?;
    let expected = format!("filesync-native|{bundle}|{platform}|{arch}|{version}");
    if signature.trusted_comment() != expected {
        return Err("签名声明的客户端、包类型、平台、架构或版本不匹配".into());
    }
    Ok(signature)
}

/// 发布与安装使用同一验签路径。接收端只允许本机构建，发布端也可审查其他目标平台的产物。
pub fn verify_publish(
    path: &Path,
    public_key: &str,
    signature: &str,
    platform: &str,
    arch: &str,
    bundle: &str,
    version: &str,
) -> Result<(u64, String), String> {
    let key = key(public_key)?;
    let signature = parse(signature, platform, arch, bundle, version)?;
    let mut stream = key.verify_stream(&signature).map_err(|_| "签名密钥或预哈希算法不匹配")?;
    let ext = if platform == "windows" { "exe" } else { "deb" };
    if !path.extension().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case(ext))
        || !path.symlink_metadata().is_ok_and(|m| m.is_file())
    {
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
        stream.update(&buf[..n]);
    }
    if size == 0 { return Err("安装包为空".into()); }
    stream.finalize().map_err(|_| "安装包签名验证失败")?;
    Ok((size, hash.finalize().to_hex().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_relabelled_metadata_and_unsigned_bytes() {
        // 合成格式样本仅验证目标匹配，不作为有效签名。
        let mut raw = [0u8; 74];
        raw[..2].copy_from_slice(b"ED");
        let encoded = STANDARD.encode(format!(
            "untrusted comment: test\n{}\ntrusted comment: filesync-native|slint-nsis|windows|x86_64|1.2.3\n{}",
            STANDARD.encode(raw), STANDARD.encode([0u8; 64])
        ));
        assert!(parse(&encoded, "windows", "x86_64", "slint-nsis", "1.2.3").is_ok());
        assert!(parse(&encoded, "windows", "aarch64", "slint-nsis", "1.2.3").is_err());
        assert!(parse(&encoded, "windows", "x86_64", "slint-nsis", "1.2.4").is_err());
        assert!(parse(&encoded, "windows", "x86_64", "nsis", "1.2.3").is_err());
    }
}
