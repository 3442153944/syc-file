//! 一次全表校验建立有序错误集合。修改后只检查写入的字段，批量粘贴完成后再统一导航。
use super::{FormTable, Value};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound::{Excluded, Unbounded};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

type Position = (u32, u32);

#[derive(Default)]
pub(super) struct Review {
    active: bool,
    errors: BTreeMap<Position, Value>,
    changed: BTreeSet<Position>,
    resolved: Option<Position>,
}

impl FormTable {
    pub(super) fn recheck(&mut self, index: u32, col: u32) {
        if !self.review.active {
            return;
        }
        let row = &self.rows[index as usize];
        let c = &self.columns[col as usize];
        let key = (index, col);
        let issue = if row["__editable"] == true {
            c.validate(c.read(row)).err()
        } else {
            None
        };
        if let Some(message) = issue {
            let detail =
                json!({"index":index,"col":col,"label":c.label,"prop":c.prop,"message":message});
            if self.review.errors.get(&key) != Some(&detail) {
                self.review.errors.insert(key, detail);
                self.review.changed.insert(key);
            }
        } else if self.review.errors.remove(&key).is_some() {
            self.review.resolved = Some(key);
            self.review.changed.insert(key);
        }
    }

    pub(super) fn recheck_row(&mut self, index: u32) {
        if self.review.active {
            for col in 0..self.column_count() {
                self.recheck(index, col)
            }
        }
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl FormTable {
    /// 新一轮校验替换旧标记。validate_detail 仍是无副作用的查询，不改变导航进度。
    pub fn start_review(&mut self) -> String {
        let errors = self.errors(None);
        let mut review = Review {
            active: !errors.is_empty(),
            ..Default::default()
        };
        for error in &errors {
            let key = (
                error["index"].as_u64().unwrap() as u32,
                error["col"].as_u64().unwrap() as u32,
            );
            review.errors.insert(key, error.clone());
        }
        self.review = review;
        Value::Array(errors).to_string()
    }

    /// 优先返回刚修正位置之后的第一项，走到表尾则回到最前面的未解决项。
    pub fn take_review(&mut self) -> Option<String> {
        let review = &mut self.review;
        if review.changed.is_empty() {
            return None;
        }
        let resolved = review.resolved.take();
        let next = resolved
            .and_then(|key| review.errors.range((Excluded(key), Unbounded)).next())
            .or_else(|| review.errors.first_key_value())
            .map(|(_, error)| error);
        let changes: Vec<_> = std::mem::take(&mut review.changed)
            .into_iter()
            .map(|key| json!([key.0, key.1, review.errors.get(&key)]))
            .collect();
        review.active = !review.errors.is_empty();
        Some(json!({"changes":changes,"resolved":resolved.is_some(),"next":next,"count":review.errors.len()}).to_string())
    }
}
