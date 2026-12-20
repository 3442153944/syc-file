use super::{tree::Stamp, Result};
mod mapper;
use mapper::LedgerMapper;
use serde_json::Value;
use std::{collections::BTreeMap, path::Path};

#[derive(Clone, Debug)]
pub struct Base {
    pub hash: String,
    pub stat: Stamp,
}

/// 按映射隔离同步基线、已执行任务回执和待处理事件。内存只缓存当前映射的基线。
pub struct Ledger {
    mapper: LedgerMapper,
    pub entries: BTreeMap<String, Base>,
}

impl Ledger {
    /// 仅加载当前映射的历史，打开后可直接用内存基线比对目录。
    pub fn open(home: &Path, scope: String) -> Result<Self> {
        let mapper = LedgerMapper::open(home, scope)?;
        let entries = mapper.list_baselines()?;
        Ok(Self { mapper, entries })
    }

    /// 先写入数据库再更新内存，写入失败时保留旧基线。
    pub fn set(&mut self, rel: &str, hash: &str, stat: Stamp) -> Result<()> {
        self.mapper.save_baseline(rel, hash, &stat)?;
        self.entries.insert(
            rel.into(),
            Base {
                hash: hash.into(),
                stat,
            },
        );
        Ok(())
    }

    pub fn remove(&mut self, rel: &str) -> Result<()> {
        self.mapper.delete_baseline(rel)?;
        self.entries.remove(rel);
        Ok(())
    }

    /// 查询任务是否已经执行，重试时可直接复用已保存的结果哈希。
    pub fn applied(&self, id: u64) -> Result<Option<String>> {
        self.mapper.find_applied_hash(id)
    }

    pub fn mark(&mut self, id: u64, hash: &str) -> Result<()> {
        self.mapper.save_receipt(id, hash)
    }

    pub fn enqueue(&self, key: &str, v: &Value) -> Result<()> {
        self.mapper.save_event(key, v)
    }

    /// 读取不会出队，只有处理成功后才能调用 done 确认。
    pub fn events(&self) -> Result<Vec<(String, Value)>> {
        self.mapper.list_events()
    }

    pub fn done(&self, key: &str) -> Result<()> {
        self.mapper.delete_event(key)
    }
}
