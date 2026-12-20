//! 同步记录映射。打开连接时绑定作用域，后续所有查询都由此处补齐作用域参数。
use super::{Base, Result, Stamp};
use rusqlite::{params, Connection};
use serde_json::Value;
use std::{collections::BTreeMap, path::Path};

pub(super) struct LedgerMapper {
    db: Connection,
    scope: String,
}

fn error(_: rusqlite::Error) -> String {
    "同步基线数据库不可用".into()
}

impl LedgerMapper {
    /// 初始化记录表，固定当前映射的作用域。
    pub(super) fn open(home: &Path, scope: String) -> Result<Self> {
        std::fs::create_dir_all(home).map_err(|_| "无法创建同步目录")?;
        let db = Connection::open(home.join("sync.db")).map_err(error)?;
        db.execute_batch(include_str!("../../sql/ledger/init.sql"))
            .map_err(error)?;

        Ok(Self { db, scope })
    }

    /// 按列名还原文件属性和哈希，不依赖查询结果的列顺序。
    pub(super) fn list_baselines(&self) -> Result<BTreeMap<String, Base>> {
        let mut stmt = self
            .db
            .prepare(include_str!("../../sql/ledger/load_baseline.sql"))
            .map_err(error)?;
        let rows = stmt
            .query_map([&self.scope], |r| {
                Ok((
                    r.get("rel")?,
                    Base {
                        hash: r.get("hash")?,
                        stat: Stamp {
                            dir: r.get("dir")?,
                            size: r.get("size")?,
                            ns: r.get("ns")?,
                        },
                    },
                ))
            })
            .map_err(error)?;
        rows.collect::<rusqlite::Result<_>>().map_err(error)
    }

    pub(super) fn save_baseline(&self, rel: &str, hash: &str, stat: &Stamp) -> Result<()> {
        self.db
            .execute(
                include_str!("../../sql/ledger/save_baseline.sql"),
                params![self.scope, rel, hash, stat.dir, stat.size, stat.ns],
            )
            .map_err(error)?;
        Ok(())
    }

    pub(super) fn delete_baseline(&self, rel: &str) -> Result<()> {
        self.db
            .execute(
                include_str!("../../sql/ledger/delete_baseline.sql"),
                params![self.scope, rel],
            )
            .map_err(error)?;
        Ok(())
    }

    /// 未执行过的任务返回 None，查询失败时不能按未执行处理。
    pub(super) fn find_applied_hash(&self, id: u64) -> Result<Option<String>> {
        use rusqlite::OptionalExtension;
        self.db
            .query_row(
                include_str!("../../sql/ledger/load_applied.sql"),
                params![self.scope, id],
                |r| r.get("hash"),
            )
            .optional()
            .map_err(error)
    }

    /// 保存已执行任务的结果哈希，再清理当前映射的旧回执，便于重试时识别重复任务。
    pub(super) fn save_receipt(&mut self, id: u64, hash: &str) -> Result<()> {
        let tx = self.db.transaction().map_err(error)?;
        tx.execute(
            include_str!("../../sql/ledger/save_applied.sql"),
            params![self.scope, id, hash],
        )
        .map_err(error)?;
        tx.execute(
            include_str!("../../sql/ledger/prune_applied.sql"),
            [&self.scope],
        )
        .map_err(error)?;
        tx.commit().map_err(error)?;
        Ok(())
    }

    /// 按事件键写入待处理队列。同一键重复到达时以最后一次内容为准。
    pub(super) fn save_event(&self, key: &str, v: &Value) -> Result<()> {
        self.db
            .execute(
                include_str!("../../sql/ledger/enqueue_event.sql"),
                params![self.scope, key, v.to_string()],
            )
            .map_err(error)?;
        Ok(())
    }

    /// 按数据库行号读取当前映射的待处理事件。读取本身不会删除记录。
    pub(super) fn list_events(&self) -> Result<Vec<(String, Value)>> {
        let mut stmt = self
            .db
            .prepare(include_str!("../../sql/ledger/load_events.sql"))
            .map_err(error)?;
        let rows = stmt
            .query_map([&self.scope], |r| {
                Ok((r.get::<_, String>("id")?, r.get::<_, String>("body")?))
            })
            .map_err(error)?;
        rows.map(|r| {
            let (k, v) = r.map_err(error)?;
            Ok((k, serde_json::from_str(&v).map_err(|_| "事件记录损坏")?))
        })
        .collect()
    }
    pub(super) fn delete_event(&self, key: &str) -> Result<()> {
        self.db
            .execute(
                include_str!("../../sql/ledger/delete_event.sql"),
                params![self.scope, key],
            )
            .map_err(error)?;
        Ok(())
    }
}
