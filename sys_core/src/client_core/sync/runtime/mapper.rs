//! 后台快照的数据映射。事务只在回调期间有效，调用方无法在事务外执行读写。
use super::Result;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};
use std::path::Path;

pub(super) struct RuntimeMapper<'db> {
    tx: Transaction<'db>,
    writable: bool,
}

fn db_error(_: rusqlite::Error) -> String {
    "后台数据库不可用".into()
}

impl RuntimeMapper<'_> {
    /// 写事务先获取写锁再读取快照。回调报错时丢弃事务，成功提交后才交付结果。
    pub(super) fn transaction<T>(
        home: &Path,
        write: bool,
        run: impl FnOnce(&RuntimeMapper<'_>) -> Result<T>,
    ) -> Result<T> {
        let mut db = Connection::open(home.join("service.db")).map_err(db_error)?;
        db.execute_batch(include_str!("../../sql/runtime/init.sql"))
            .map_err(db_error)?;
        let behavior = if write {
            TransactionBehavior::Immediate
        } else {
            TransactionBehavior::Deferred
        };
        let tx = db.transaction_with_behavior(behavior).map_err(db_error)?;
        let mapper = RuntimeMapper {
            tx,
            writable: write,
        };
        let result = run(&mapper)?;
        mapper.tx.commit().map_err(db_error)?;
        Ok(result)
    }

    /// 返回完整密文，空表表示尚未保存过后台配置。
    pub(super) fn find_snapshot(&self) -> Result<Option<Vec<u8>>> {
        self.tx
            .query_row(include_str!("../../sql/runtime/load.sql"), [], |row| {
                row.get("body")
            })
            .optional()
            .map_err(db_error)
    }

    /// 替换唯一的快照记录。误将写入命令登记为只读命令时拒绝执行。
    pub(super) fn save_snapshot(&self, sealed: &[u8]) -> Result<()> {
        if !self.writable {
            return Err("只读事务不能写入后台配置".into());
        }
        self.tx
            .execute(include_str!("../../sql/runtime/save.sql"), [sealed])
            .map_err(db_error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rollback_and_read_only_guard() {
        let home = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&home).unwrap();
        RuntimeMapper::transaction(&home, true, |db| db.save_snapshot(b"original")).unwrap();

        // 先执行写入，再模拟后续步骤失败，验证事务回滚而非仅验证输入检查。
        let failed: Result<()> = RuntimeMapper::transaction(&home, true, |db| {
            db.save_snapshot(b"partial")?;
            Err("模拟提交前失败".into())
        });
        assert_eq!(failed.unwrap_err(), "模拟提交前失败");
        RuntimeMapper::transaction(&home, false, |db| {
            assert_eq!(db.find_snapshot()?.as_deref(), Some(b"original".as_slice()));
            assert!(db.save_snapshot(b"forbidden").is_err());
            Ok(())
        })
        .unwrap();
        let saved = RuntimeMapper::transaction(&home, false, |db| db.find_snapshot()).unwrap();
        assert_eq!(saved, Some(b"original".to_vec()));
        std::fs::remove_dir_all(home).unwrap();
    }
}
