//! 表格操作历史按用户提交的事务保存，宿主在批量操作完成后记录一次。
//! 共享未变化的业务行和初始化值，撤销时保留禁用状态和原始重置基线。
use super::{Column, FormTable, Value};
use crate::yl_table_core::Grid;
use std::{
    collections::{BTreeSet, VecDeque},
    sync::Arc,
};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

struct State {
    rows: Vec<Arc<Value>>,
    original: Vec<Arc<Value>>,
    columns: Arc<Vec<Column>>,
    disabled: BTreeSet<(u32, u32)>,
    layout: String,
    selection: Vec<u32>,
}
fn shared(rows: &[Value], old: Option<&[Arc<Value>]>) -> Vec<Arc<Value>> {
    rows.iter()
        .enumerate()
        .map(|(i, r)| {
            old.and_then(|a| a.get(i))
                .filter(|v| v.as_ref() == r)
                .cloned()
                .unwrap_or_else(|| Arc::new(r.clone()))
        })
        .collect()
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct TableHistory {
    limit: usize,
    states: VecDeque<State>,
    cursor: usize,
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl TableHistory {
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen(constructor))]
    pub fn new(limit: u32) -> Self {
        Self {
            limit: limit as usize,
            states: VecDeque::new(),
            cursor: 0,
        }
    }
    pub fn record(&mut self, form: &FormTable, grid: &Grid, layout: String) {
        if self.limit == 0 {
            return;
        }
        let prev = self.states.get(self.cursor);
        let rows = shared(&form.rows, prev.map(|s| s.rows.as_slice()));
        let original = shared(&form.original, prev.map(|s| s.original.as_slice()));
        if prev.is_some_and(|p| {
            p.rows == rows
                && p.original == original
                && p.layout == layout
                && p.disabled == form.disabled
                && Arc::ptr_eq(&p.columns, &form.columns)
        }) {
            return;
        }
        self.states.truncate(self.cursor + 1);
        self.states.push_back(State {
            rows,
            original,
            columns: form.columns.clone(),
            disabled: form.disabled.clone(),
            layout,
            selection: grid.selection(),
        });
        if self.states.len() > self.limit + 1 {
            self.states.pop_front();
        }
        self.cursor = self.states.len() - 1;
    }
    pub fn can_undo(&self) -> bool {
        self.cursor > 0
    }
    pub fn can_redo(&self) -> bool {
        self.cursor + 1 < self.states.len()
    }
    pub fn restore(&mut self, form: &mut FormTable, redo: bool) -> Option<String> {
        if redo && !self.can_redo() || !redo && !self.can_undo() {
            return None;
        }
        self.cursor = if redo {
            self.cursor + 1
        } else {
            self.cursor - 1
        };
        let s = &self.states[self.cursor];
        form.rows = s.rows.iter().map(|v| v.as_ref().clone()).collect();
        form.original = s.original.iter().map(|v| v.as_ref().clone()).collect();
        form.columns = s.columns.clone();
        form.disabled = s.disabled.clone();
        form.previous.clear();
        form.switches.clear();
        form.review = Default::default();
        form.paste_issue = None;
        Some(serde_json::json!({"layout":s.layout,"selection":s.selection}).to_string())
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl FormTable {
    /// 只清空允许清空的主格。跳过只读、禁用、开关和自定义接管的内容。
    pub fn clear_selection(&mut self, grid: &Grid) -> Result<String, String> {
        let s = grid.selection();
        let mut changes = vec![];
        for r in s[0].min(s[2]).max(1)..=s[0].max(s[2]) {
            for c in s[1].min(s[3])..=s[1].max(s[3]) {
                if !grid.is_taken_over(r, c)
                    && grid.root_cell(r, c) == [r, c]
                    && self.clear_input(r - 1, c).is_ok()
                {
                    changes.push((r, c, self.text(r - 1, c)?));
                }
            }
        }
        Ok(serde_json::to_string(&changes).unwrap())
    }
    pub fn append_row(&mut self, row: &str, key: &str) -> Result<(), String> {
        let v: Value = serde_json::from_str(row).map_err(|e| e.to_string())?;
        if !v.is_object() {
            return Err("新增行必须是对象".into());
        }
        if !key.is_empty()
            && (!matches!(v.get(key), Some(Value::Number(_) | Value::String(_)))
                || self.rows.iter().any(|r| r[key] == v[key]))
        {
            return Err("新增行缺少唯一主键".into());
        }
        for c in self.columns.iter() {
            c.check_path(std::slice::from_ref(&v))?;
            if c.format(c.read(&v)).contains(['\r', '\n', '\t']) {
                return Err("新增行包含非法换行或制表符".into());
            }
        }
        self.original.push(v.clone());
        self.rows.push(v);
        Ok(())
    }
    pub fn append_column(&mut self, column: &str) -> Result<(), String> {
        let mut cols: Vec<Value> =
            serde_json::from_str(&self.columns_json()).map_err(|e| e.to_string())?;
        cols.push(serde_json::from_str(column).map_err(|e| e.to_string())?);
        let next = Self::new(&Value::Array(cols).to_string(), &self.data_json())?;
        let c = next.columns.last().unwrap();
        c.check_path(&self.original)?;
        if self
            .rows
            .iter()
            .chain(&self.original)
            .any(|r| c.format(c.read(r)).contains(['\r', '\n', '\t']))
        {
            return Err("新增列包含非法换行或制表符".into());
        }
        self.columns = next.columns;
        Ok(())
    }
    /// 外部合计按字段名或业务主键对齐。未提供的项显示为空，不能混入当前页的局部合计。
    /// 行键使用 JSON 对象键的字符串形式，排序后重新定位，无需调用方重排合计值。
    pub fn external_totals(
        &self,
        values: &str,
        row_key: &str,
        by_row: bool,
    ) -> Result<String, String> {
        let map: serde_json::Map<String, Value> =
            serde_json::from_str(values).map_err(|e| e.to_string())?;
        if map
            .values()
            .any(|v| !matches!(v, Value::Number(_) | Value::String(_) | Value::Null))
        {
            return Err("外部合计仅支持数字、字符串或 null".into());
        }
        let out: Vec<_> = if by_row {
            self.rows
                .iter()
                .map(|row| match &row[row_key] {
                    Value::String(id) => map.get(id),
                    Value::Number(id) => map.get(&id.to_string()),
                    _ => None,
                })
                .collect()
        } else {
            self.columns.iter().map(|col| map.get(&col.prop)).collect()
        };
        serde_json::to_string(&out).map_err(|e| e.to_string())
    }

    /// 左右合计按行，表头上方或底部按列。只累加数值，布尔、空值和字符串不强制转换。
    pub fn totals(&self, fields: &str, by_row: bool) -> Result<String, String> {
        let fields: Vec<String> = serde_json::from_str(fields).map_err(|e| e.to_string())?;
        let mut sums = vec![
            None;
            if by_row {
                self.rows.len()
            } else {
                self.columns.len()
            }
        ];
        for (i, c) in self.columns.iter().enumerate() {
            if !fields.is_empty() && !fields.contains(&c.prop) {
                continue;
            }
            for (r, row) in self.rows.iter().enumerate() {
                if let Some(n) = c.read(row).as_f64() {
                    *sums[if by_row { r } else { i }].get_or_insert(0f64) += n
                }
            }
        }
        Ok(serde_json::to_string(&sums).unwrap())
    }
}
#[test]
fn undo_limit_and_sort() {
    let mut f = FormTable::new(
        r#"[{"prop":"n","label":"数量","editProps":{"as":"input-number"}}]"#,
        r#"[{"n":10,"__editable":true},{"n":2,"__editable":true}]"#,
    )
    .unwrap();
    let mut g = Grid::new(3, 1, 100, 32).unwrap();
    g.select(1, 0, false);
    f.sort_column(&mut g, 0, false).unwrap();
    assert_eq!(g.selection()[2], 2);
    assert_eq!(f.totals("[]", false).unwrap(), "[12.0]");
    let mut history = TableHistory::new(100);
    for i in 0..=102 {
        f.edit(0, 0, &i.to_string()).unwrap();
        history.record(&f, &g, "{}".into());
    }
    for _ in 0..100 {
        history.restore(&mut f, false).unwrap();
    }
    assert!(!history.can_undo());
    assert_eq!(f.text(0, 0).unwrap(), "2");
    history.restore(&mut f, true).unwrap();
    assert_eq!(f.text(0, 0).unwrap(), "3");
    f.append_column(r#"{"label":"名称","prop":"name"}"#)
        .unwrap();
    history.record(&f, &g, "{}".into());
    assert!(!history.can_redo());
}

#[test]
fn external_totals_follow_keys() {
    let mut f = FormTable::new(
        r#"[{"label":"订单","prop":"key"},{"prop":"cost","label":"金额"}]"#,
        r#"[{"key":"A","cost":7},{"key":2,"cost":1}]"#,
    )
    .unwrap();
    let mut g = Grid::new(3, 2, 100, 32).unwrap();
    let values = r#"{"A":"7.00","2":0}"#;
    assert_eq!(
        f.external_totals(values, "key", true).unwrap(),
        r#"["7.00",0]"#
    );
    f.sort_column(&mut g, 1, false).unwrap();
    assert_eq!(
        f.external_totals(values, "key", true).unwrap(),
        r#"[0,"7.00"]"#
    );
    assert_eq!(
        f.external_totals(r#"{"cost":"108.50"}"#, "key", false)
            .unwrap(),
        r#"[null,"108.50"]"#
    );
    assert!(f.external_totals(r#"{"cost":[]}"#, "key", false).is_err());
    assert_eq!(f.totals(r#"["cost"]"#, false).unwrap(), "[null,8.0]");
}
