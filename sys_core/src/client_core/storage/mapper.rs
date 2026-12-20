//! 设备身份与设置的 SQLite 映射。这里只处理密文字节，不接触签名私钥。
use super::Result;
use rusqlite::{Connection, OptionalExtension};
use std::path::Path;

pub(super) struct IdentityMapper {
    db: Connection,
}

fn db_err(e: rusqlite::Error) -> String {
    format!("本地数据库错误 {:?}", e.sqlite_error_code())
}

impl IdentityMapper {
    /// 仅持有目录写锁的调用方可以初始化数据库，拒绝打开高于当前支持版本的库。
    pub(super) fn open(root: &Path) -> Result<Self> {
        let db = Connection::open(root.join("filesync.db")).map_err(db_err)?;
        let version: i32 = db
            .query_row(include_str!("../sql/identity/version.sql"), [], |r| {
                r.get(0)
            })
            .map_err(db_err)?;
        if version > 1 {
            return Err("数据库版本过新".into());
        }
        db.execute_batch(include_str!("../sql/identity/configure.sql"))
            .map_err(db_err)?;
        if version == 0 {
            db.execute_batch(include_str!("../sql/identity/init.sql"))
                .map_err(db_err)?;
        }
        Ok(Self { db })
    }

    /// 只读连接不执行建表或版本迁移，可与配对写进程同时使用。
    pub(super) fn reader(root: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(
            root.join("filesync.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .map_err(db_err)?;
        Ok(Self { db })
    }

    /// 未创建身份时返回 None，数据库错误不得被误判为首次启动。
    pub(super) fn find_identity(&self) -> Result<Option<Vec<u8>>> {
        self.db
            .query_row(
                include_str!("../sql/identity/load_identity.sql"),
                [],
                |row| row.get("sealed"),
            )
            .optional()
            .map_err(db_err)
    }

    /// 单例身份只允许首次插入，禁止静默替换已配对的身份。
    pub(super) fn insert_identity(&self, sealed: &[u8]) -> Result<()> {
        self.db
            .execute(
                include_str!("../sql/identity/insert_identity.sql"),
                [sealed],
            )
            .map_err(db_err)?;
        Ok(())
    }

    pub(super) fn save_setting(&self, name: &str, value: &str) -> Result<()> {
        self.db
            .execute(
                include_str!("../sql/identity/save_setting.sql"),
                [name, value],
            )
            .map_err(db_err)?;
        Ok(())
    }
    pub(super) fn find_setting(&self, name: &str) -> Result<Option<String>> {
        self.db
            .query_row(
                include_str!("../sql/identity/load_setting.sql"),
                [name],
                |r| r.get("value"),
            )
            .optional()
            .map_err(db_err)
    }
}
