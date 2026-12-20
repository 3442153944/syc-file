use super::Result;
use fs2::FileExt;
use ring::{
    aead,
    rand::{SecureRandom, SystemRandom},
    signature::Ed25519KeyPair,
};
mod mapper;
use mapper::IdentityMapper;
use std::{
    fs::{File, OpenOptions},
    io::Write,
    path::Path,
};

pub(super) struct Store {
    pub key: Ed25519KeyPair,
    db: IdentityMapper,
    _lock: Option<File>,
}
pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0; N];
    SystemRandom::new()
        .fill(&mut b)
        .map_err(|_| "随机源不可用")?;
    Ok(b)
}

impl Store {
    /// 取得目录写锁后初始化数据库并加载设备身份。已有密文无法解密时返回错误，避免更换身份。
    pub fn open(root: &Path) -> Result<Self> {
        std::fs::create_dir_all(root).map_err(|_| "无法打开私有目录")?;
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("runtime.lock"))
            .map_err(|_| "无法建立实例锁")?;
        FileExt::try_lock_exclusive(&lock).map_err(|_| "运行实例已存在")?;
        let db = IdentityMapper::open(root)?;
        Self::load(root, db, Some(lock))
    }

    /// 供独立同步进程读取现有身份。目录尚未完成配对初始化时返回错误。
    pub fn reader(root: &Path) -> Result<Self> {
        let db = IdentityMapper::reader(root)?;
        Self::load(root, db, None)
    }
    fn load(root: &Path, db: IdentityMapper, lock: Option<File>) -> Result<Self> {
        let sealed = db.find_identity()?;
        // 宿主提供不参与备份的私有目录。仅复制数据库无法完成签名，
        // 但复制整个目录会同时带走密钥，本方案无法防御这种情况。
        let path = root.join("device.key");
        if sealed.is_none() && lock.is_none() {
            return Err("请先申请配对".into());
        }
        if sealed.is_none() && !path.exists() {
            let mut opts = OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let mut file = opts.open(&path).map_err(|_| "设备密钥创建失败")?;
            file.write_all(&random::<32>()?)
                .and_then(|_| file.sync_all())
                .map_err(|_| "设备密钥保存失败")?;
        }
        let secret = std::fs::read(path).map_err(|_| "设备密钥缺失")?;
        let kek = aead::LessSafeKey::new(
            aead::UnboundKey::new(&aead::AES_256_GCM, &secret).map_err(|_| "设备密钥错误")?,
        );
        let aad = aead::Aad::from(b"filesync.device.ed25519.v1");
        let key = if let Some(mut blob) = sealed {
            if blob.len() != 60 {
                return Err("密钥记录损坏".into());
            }
            let nonce =
                aead::Nonce::try_assume_unique_for_key(&blob[..12]).map_err(|_| "无效随机数")?;
            let seed = kek
                .open_in_place(nonce, aad, &mut blob[12..])
                .map_err(|_| "设备密钥不匹配")?;
            Ed25519KeyPair::from_seed_unchecked(seed).map_err(|_| "身份密钥无效")?
        } else {
            let mut seed = random::<32>()?.to_vec();
            let key = Ed25519KeyPair::from_seed_unchecked(&seed).map_err(|_| "身份创建失败")?;
            let nonce = random::<12>()?;
            kek.seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(nonce), aad, &mut seed)
                .map_err(|_| "身份保护失败")?;
            let blob = [nonce.to_vec(), seed].concat();
            db.insert_identity(&blob)?;
            key
        };
        Ok(Self {
            db,
            key,
            _lock: lock,
        })
    }

    pub fn set(&self, name: &str, value: &str) -> Result<()> {
        self.db.save_setting(name, value)
    }

    pub fn get(&self, name: &str) -> Result<Option<String>> {
        self.db.find_setting(name)
    }
}
