//! 桌面节点池：仅 ddns 随程序提供，自定义中转按保存顺序进入传输调度器。
use crate::{auth, settings};
use serde::{Deserialize, Serialize};
use std::{fs, io::{self, Write}, sync::RwLock};
use uuid::Uuid;

pub(super) const DDNS: &str = "https://ddns.sunyuanling.cn:8443/file";
static POOL: RwLock<Vec<Relay>> = RwLock::new(Vec::new());

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Relay {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub parent: Option<String>,
}

fn defaults() -> Vec<Relay> {
    vec![Relay {
        id: "ddns".into(), name: "主节点 · ddns".into(), url: DDNS.into(), parent: None,
    }]
}

pub(super) fn load() -> Result<(), String> {
    let mut items = defaults();
    let dir = settings::ensure_folder()?;
    match fs::read(dir.join("nodes.json")) {
        Ok(bytes) => {
            let saved: Vec<Relay> = serde_json::from_slice(&bytes).map_err(|_| "节点配置格式错误")?;
            for mut node in saved {
                node.url = auth::base(&node.url)?.to_owned();
                if !items.iter().any(|n| n.url == node.url || n.id == node.id) {
                    items.push(node);
                }
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            // 旧版只存一个手填地址。active-node 只是选择记录，不能把已移除的预设重新导入。
            if let Ok(old) = fs::read_to_string(dir.join("custom-node")) {
                if let Ok(url) = auth::base(&old) {
                    if url != DDNS {
                        upsert(&mut items, "", "自定义节点", url, "")?;
                    }
                }
            }
        }
        Err(e) => return Err(format!("读取节点列表失败：{e}")),
    }
    *POOL.write().unwrap() = items;
    Ok(())
}

pub(super) fn snapshot() -> Vec<Relay> {
    let nodes = POOL.read().unwrap();
    if nodes.is_empty() { defaults() } else { nodes.clone() }
}

pub(super) fn save(items: Vec<Relay>) -> Result<(), String> {
    let dir = settings::ensure_folder()?;
    let file = dir.join("nodes.json");
    let mut temp = tempfile::NamedTempFile::new_in(&dir).map_err(|e| e.to_string())?;
    serde_json::to_writer_pretty(&mut temp, &items[1..]).map_err(|e| e.to_string())?;
    temp.flush().map_err(|e| e.to_string())?;
    temp.persist(file).map_err(|e| format!("保存节点列表失败：{e}"))?;
    *POOL.write().unwrap() = items;
    Ok(())
}

pub(super) fn upsert(items: &mut Vec<Relay>, original: &str, name: &str, url: &str, upstream: &str) -> Result<(), String> {
    let name = if name.trim().is_empty() { url } else { name.trim() };
    if original == DDNS { return Err("主节点不能修改".into()); }
    if items.iter().any(|n| n.url == url && n.url != original) {
        return Err("该节点地址已存在".into());
    }
    let parent = if upstream.is_empty() { None } else {
        Some(items.iter().find(|n| n.url == upstream).ok_or("上游节点不存在")?.id.clone())
    };
    let id = if original.is_empty() { Uuid::new_v4().to_string() } else {
        items.iter().find(|n| n.url == original).ok_or("节点已删除")?.id.clone()
    };
    // 上游用稳定编号关联，改名和更换地址都不改变子节点的带宽关系。
    let mut cursor = parent.as_deref();
    for _ in 0..items.len() {
        let Some(key) = cursor else { break };
        if key == id { return Err("不能循环引用上游节点".into()); }
        cursor = items.iter().find(|n| n.id == key).ok_or("上游节点不存在")?.parent.as_deref();
    }
    if cursor.is_some() { return Err("上游节点存在循环".into()); }
    let record = Relay { id, name: name.into(), url: url.into(), parent };
    if let Some(row) = items.iter_mut().find(|n| n.url == original) {
        *row = record;
    } else {
        items.push(record);
    }
    Ok(())
}

pub(super) fn remove(items: &mut Vec<Relay>, url: &str) -> Result<(), String> {
    if url == DDNS { return Err("主节点不能删除".into()); }
    let i = items.iter().position(|n| n.url == url).ok_or("节点不存在")?;
    let old = items.remove(i);
    for node in items {
        if node.parent.as_ref() == Some(&old.id) { node.parent = old.parent.clone(); }
    }
    Ok(())
}

#[test]
fn manual_relays_keep_parent_by_id() {
    let mut list = defaults();
    assert_eq!(list.len(), 1);
    upsert(&mut list, "", "甲", "https://a.test", DDNS).unwrap();
    upsert(&mut list, "", "乙", "https://b.test", "https://a.test").unwrap();
    assert!(upsert(&mut list, "https://a.test", "甲", "https://c.test", "https://b.test").is_err());
    upsert(&mut list, "https://a.test", "甲", "https://c.test", DDNS).unwrap();
    assert_eq!(list[2].parent.as_ref(), Some(&list[1].id));
    remove(&mut list, "https://c.test").unwrap();
    assert_eq!(list[1].parent.as_deref(), Some("ddns"));
    assert!(remove(&mut list, DDNS).is_err());
}

#[test]
fn only_ddns_is_preconfigured() {
    let mut list = defaults();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, "ddns");
    assert!(upsert(&mut list, "", "重复", DDNS, "").is_err());
    upsert(&mut list, "", "", "https://relay.test/file", "").unwrap();
    assert_eq!(list[1].name, "https://relay.test/file");
    let saved = serde_json::to_string(&list[1..]).unwrap();
    let restored: Vec<Relay> = serde_json::from_str(&saved).unwrap();
    assert_eq!(restored[0].id, list[1].id);
    assert_eq!(restored[0].url, list[1].url);
}
