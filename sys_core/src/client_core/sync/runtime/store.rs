//! 统一管理后台快照的事务、加密与落盘。业务层只决定返回结果还是提交新状态。
use super::mapper::RuntimeMapper;
use super::{random, Result, State};
use ring::aead;
use serde_json::Value;
use std::{io::Write, path::Path};

pub(super) enum Decision {
    /// 查询或忽略过期操作，保持原记录不变。
    Reply(Value),
    /// 将新状态整体写入，提交成功后才向调用方返回结果。
    Save { state: State, reply: Value },
}

/// 仅首次写入允许创建密钥。已有密文缺少密钥时必须报错，不能生成新密钥覆盖旧状态。
fn seal_key(home: &Path, create: bool) -> Result<aead::LessSafeKey> {
    let file = home.join("service.key");
    if create && !file.exists() {
        let mut opts = std::fs::OpenOptions::new();
        opts.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let secret = random::<32>()?;
        let mut f = opts.open(&file).map_err(|_| "运行密钥创建失败")?;
        f.write_all(&secret)
            .and_then(|_| f.sync_all())
            .map_err(|_| "运行密钥保存失败")?;
    }
    let key = std::fs::read(file).map_err(|_| "运行密钥不可用")?;
    Ok(aead::LessSafeKey::new(
        aead::UnboundKey::new(&aead::AES_256_GCM, &key).map_err(|_| "运行密钥错误")?,
    ))
}

/// 将密文绑定到后台快照格式，变更此标识需要迁移已有数据。
fn aad() -> aead::Aad<&'static [u8]> {
    aead::Aad::from(b"filesync.runtime.v1" as &[u8])
}

/// 在同一读事务中读取完整配置，恢复任务时无需经过 JSON 消息往返。
pub(super) fn read(home: &Path) -> Result<State> {
    std::fs::create_dir_all(home).map_err(|_| "后台目录不可用")?;
    RuntimeMapper::transaction(home, false, |mapper| decode(home, mapper.find_snapshot()?))
}

/// 业务回调选择是否保存，失败时不提交修改。
pub(super) fn access(
    home: &Path,
    write: bool,
    apply: impl FnOnce(State) -> Result<Decision>,
) -> Result<Value> {
    std::fs::create_dir_all(home).map_err(|_| "后台目录不可用")?;
    RuntimeMapper::transaction(home, write, |mapper| {
        let current = decode(home, mapper.find_snapshot()?)?;
        match apply(current)? {
            Decision::Reply(value) => Ok(value),
            Decision::Save { state, reply } => {
                mapper.save_snapshot(&encode(home, &state)?)?;
                Ok(reply)
            }
        }
    })
}

/// 只有空表才能使用初始配置，密文受损时必须保留原记录并返回错误。
fn decode(home: &Path, row: Option<Vec<u8>>) -> Result<State> {
    // 记录依次为 12 字节随机数、密文和 16 字节认证标签。
    Ok(if let Some(mut blob) = row {
        if blob.len() < 28 {
            return Err("后台记录无效".into());
        }
        let nonce = aead::Nonce::try_assume_unique_for_key(&blob[..12]).map_err(|_| "记录损坏")?;
        let plain = seal_key(home, false)?
            .open_in_place(nonce, aad(), &mut blob[12..])
            .map_err(|_| "后台记录校验失败")?;
        serde_json::from_slice(plain).map_err(|_| "后台记录解码失败")?
    } else {
        State::default()
    })
}

/// 限制明文大小，为每次保存生成新的随机数，并将认证标签附在密文末尾。
fn encode(home: &Path, state: &State) -> Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec(state).map_err(|_| "后台配置编码错误")?;
    if bytes.len() > 256 * 1024 {
        return Err("后台配置过大".into());
    }
    let nonce = random::<12>()?;
    seal_key(home, true)?
        .seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(nonce), aad(), &mut bytes)
        .map_err(|_| "后台配置加密失败")?;
    Ok([&nonce[..], &bytes].concat())
}
