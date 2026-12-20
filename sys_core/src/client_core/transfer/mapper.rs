//! 单写者持有操作系统文件锁。任务标识仅用于定位，业务字段在写库前统一加密。
use super::{Result, Task};
use crate::client_core::storage::random;
use ring::aead;
use rusqlite::{params, Connection};
use std::{
    fs::{File, OpenOptions},
    io::Write,
    path::Path,
};

pub(super) struct TransferMapper {
    db: Connection,
    key: aead::LessSafeKey,
    _lock: File,
}
fn err(_: rusqlite::Error) -> String {
    "无法访问传输数据库".into()
}
impl TransferMapper {
    pub fn open(home: &Path) -> Result<(Self, Vec<Task>)> {
        std::fs::create_dir_all(home).map_err(|_| "传输目录不可用")?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(home.join("transfer.lock"))
            .map_err(|_| "无法创建传输锁")?;
        fs2::FileExt::try_lock_exclusive(&lock).map_err(|_| "已有传输进程运行")?;
        let db = Connection::open(home.join("transfer.db")).map_err(err)?;
        db.execute_batch(include_str!("../sql/transfer/init.sql"))
            .map_err(err)?;
        let rows = {
            let mut query = db
                .prepare(include_str!("../sql/transfer/load.sql"))
                .map_err(err)?;
            let rows = query
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
                })
                .map_err(err)?;
            rows.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?
        };
        let path = home.join("transfer.key");
        if rows.is_empty() && !path.exists() {
            let mut opts = OpenOptions::new();
            opts.create_new(true).write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let data = random::<32>()?;
            let mut f = opts.open(&path).map_err(|_| "无法创建传输密钥")?;
            f.write_all(&data)
                .and_then(|_| f.sync_all())
                .map_err(|_| "无法保存传输密钥")?;
        }
        let secret = std::fs::read(path).map_err(|_| "传输密钥缺失")?;
        let key = aead::LessSafeKey::new(
            aead::UnboundKey::new(&aead::AES_256_GCM, &secret).map_err(|_| "传输密钥错误")?,
        );
        let mut tasks = Vec::new();
        for (id, mut data) in rows {
            if data.len() < 28 {
                return Err("传输记录损坏".into());
            }
            let nonce = aead::Nonce::try_assume_unique_for_key(&data[..12])
                .map_err(|_| "传输随机数错误")?;
            let plain = key
                .open_in_place(nonce, aead::Aad::from(id.as_bytes()), &mut data[12..])
                .map_err(|_| "传输记录校验失败")?;
            let mut task: Task = serde_json::from_slice(plain).map_err(|_| "传输记录无效")?;
            if task.id != id {
                return Err("传输编号不匹配".into());
            }
            if task.state == super::State::Running {
                task.state = super::State::Queued;
            }
            tasks.push(task);
        }
        Ok((
            Self {
                db,
                key,
                _lock: lock,
            },
            tasks,
        ))
    }
    pub fn save(&self, t: &Task) -> Result<()> {
        let mut payload = serde_json::to_vec(t).map_err(|_| "任务编码失败")?;
        let nonce = random::<12>()?;
        self.key
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(t.id.as_bytes()),
                &mut payload,
            )
            .map_err(|_| "任务加密失败")?;
        self.db
            .execute(
                include_str!("../sql/transfer/save.sql"),
                params![t.id, [&nonce[..], &payload].concat()],
            )
            .map_err(err)?;
        Ok(())
    }
    pub fn remove(&self, id: &str) -> Result<()> {
        self.db
            .execute(include_str!("../sql/transfer/remove.sql"), [id])
            .map_err(err)?;
        Ok(())
    }
    /// 只写交接时被打断的任务，保持其他任务和队列顺序不变。
    pub fn checkpoint(&self, tasks: &[&Task]) -> Result<()> {
        let tx = self.db.unchecked_transaction().map_err(err)?;
        for task in tasks {
            self.save(task)?;
        }
        tx.commit().map_err(err)
    }
    /// 切换账号时整体撤回运行授权，避免崩溃后只暂停一半任务。
    pub fn save_batch(&self, tasks: &[Task]) -> Result<()> {
        let tx = self.db.unchecked_transaction().map_err(err)?;
        tx.execute(include_str!("../sql/transfer/clear.sql"), [])
            .map_err(err)?;
        for task in tasks {
            self.save(task)?;
        }
        tx.commit().map_err(err)
    }
}
