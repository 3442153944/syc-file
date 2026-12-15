//! 只为订阅的列记录变化。每格仅保留尚未消费的首个旧值，滚动和动画不生成表单事件。
use super::{FormTable, Kind, Value};
use serde_json::json;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

impl FormTable {
    pub(super) fn write_cell(&mut self, index: u32, col: u32, next: Value) {
        let column = &self.columns[col as usize];
        let row = &mut self.rows[index as usize];
        if self.watched.contains(&col) {
            let old = column.read(row);
            if *old != next {
                self.previous
                    .entry((index, col))
                    .or_insert_with(|| old.clone());
            }
        }
        self.switches.remove(&(index, col));
        column.write(row, next);
        self.recheck(index, col);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl FormTable {
    pub fn watch_field(&mut self, col: u32, enabled: bool) -> Result<(), String> {
        self.column(col)?;
        if enabled {
            self.watched.insert(col);
        } else {
            self.watched.remove(&col);
            self.previous.retain(|&(_, c), _| c != col);
        }
        Ok(())
    }

    /// 宿主在同步显示值后取出本次提交。多选的自建项只有确认后才通知，取消不产生事件。
    pub fn take_change(&mut self, index: u32, col: u32) -> Option<String> {
        let previous = self.previous.remove(&(index, col))?;
        let column = &self.columns[col as usize];
        let row = &self.rows[index as usize];
        let value = column.read(row);
        if value == &previous {
            return None;
        }
        let mut created = Vec::new();
        if let Some(edit) = column
            .edit_props
            .as_ref()
            .filter(|e| e.kind == Kind::Select && e.options.allow_create)
        {
            let items = value
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_else(|| std::slice::from_ref(value));
            for item in items {
                if item.is_string()
                    && !previous.as_array().is_some_and(|old| old.contains(item))
                    && !edit.options.options.iter().any(|o| o.value == *item)
                {
                    created.push(item);
                }
            }
        }
        Some(
            json!({"index":index,"col":col,"prop":column.prop,"row":row,"value":value,
            "previous":previous,"created":created})
            .to_string(),
        )
    }
}
