//! 排序由宿主决定。以稳定行键接收排序结果，原始值与禁用状态随业务行一起移动。
use super::{FormTable, Value};
use crate::yl_table_core::Grid;
use std::collections::BTreeMap;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl FormTable {
    /// 排序仅改变现有数据的排列及字段值。先验证整批结果，避免失败后网格和表单各显示一半。
    pub fn apply_sorted_rows(
        &mut self,
        grid: &mut Grid,
        rows: &str,
        row_key: &str,
    ) -> Result<(), String> {
        let rows: Vec<Value> =
            serde_json::from_str(rows).map_err(|e| format!("排序数据无效 {e}"))?;
        if rows.len() != self.rows.len() {
            return Err("排序返回的行数与原数据不一致".into());
        }
        let key = |row: &Value| match &row[row_key] {
            id @ (Value::String(_) | Value::Number(_)) => Ok(id.to_string()),
            _ => Err(format!("排序需要稳定的行键 {row_key}")),
        };
        let mut ids = BTreeMap::new();
        for (i, row) in self.rows.iter().enumerate() {
            if ids.insert(key(row)?, i).is_some() {
                return Err("原始行键重复".into());
            }
        }
        let mut positions = vec![0; rows.len()];
        let mut original = Vec::with_capacity(rows.len());
        for (i, row) in rows.iter().enumerate() {
            let old = ids.remove(&key(row)?).ok_or("排序结果包含重复或未知行键")?;
            positions[old] = i as u32;
            original.push(self.original[old].clone());
        }
        self.reorder(grid, rows, original, positions)
    }

    /// 内部排序使用原始值，空值始终排在末尾。同值保持输入次序，未设置业务主键也可排序。
    pub fn sort_column(
        &mut self,
        grid: &mut Grid,
        col: u32,
        descending: bool,
    ) -> Result<(), String> {
        let field = self.column(col)?;
        let mut order: Vec<usize> = (0..self.rows.len()).collect();
        order.sort_by(|&a, &b| {
            let (a, b) = (field.read(&self.rows[a]), field.read(&self.rows[b]));
            if a.is_null() || b.is_null() {
                return a.is_null().cmp(&b.is_null());
            }
            let cmp = match (a, b) {
                (Value::Number(x), Value::Number(y)) => {
                    match (x.as_i64(), y.as_i64(), x.as_u64(), y.as_u64()) {
                        (Some(l), Some(r), _, _) => l.cmp(&r),
                        (_, _, Some(l), Some(r)) => l.cmp(&r),
                        _ => x
                            .as_f64()
                            .partial_cmp(&y.as_f64())
                            .unwrap_or(std::cmp::Ordering::Equal),
                    }
                }
                (Value::String(l), Value::String(r)) => l.cmp(r),
                _ => super::display(a).cmp(&super::display(b)),
            };
            if descending {
                cmp.reverse()
            } else {
                cmp
            }
        });
        let mut positions = vec![0; order.len()];
        for (i, &old) in order.iter().enumerate() {
            positions[old] = i as u32
        }
        self.reorder(
            grid,
            order.iter().map(|&i| self.rows[i].clone()).collect(),
            order.iter().map(|&i| self.original[i].clone()).collect(),
            positions,
        )
    }
}
impl FormTable {
    fn reorder(
        &mut self,
        grid: &mut Grid,
        rows: Vec<Value>,
        original: Vec<Value>,
        positions: Vec<u32>,
    ) -> Result<(), String> {
        for c in self.columns.iter() {
            c.check_path(&rows)?
        }
        let next = Self {
            columns: self.columns.clone(),
            rows,
            original,
            disabled: self
                .disabled
                .iter()
                .map(|&(r, c)| (positions[r as usize], c))
                .collect(),
            watched: self.watched.clone(),
            review: Default::default(),
            paste_issue: None,
            previous: Default::default(),
            switches: Default::default(),
            panel_motion: Default::default(),
        };
        next.populate(grid)?;
        // 选区不能在排序后无意扩大为夹在两个端点之间的新记录。保留活动记录，收起跨行选区。
        let s = grid.selection();
        let row = if s[2] == 0 {
            0
        } else {
            positions[s[2] as usize - 1] + 1
        };
        grid.select(row, if s[0] == s[2] { s[1] } else { s[3] }, false);
        grid.select(row, s[3], true);
        *self = next;
        Ok(())
    }
}
