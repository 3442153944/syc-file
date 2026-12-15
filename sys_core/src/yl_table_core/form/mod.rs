//! 数据行从零开始，表头由宿主决定是否显示。JSON 只用于边界传输，滚动和绘制不解析表单。
mod calendar;
mod controls;
mod panel;
pub use panel::{Action, Button, FormPanel};
mod date;
mod events;
mod field;
mod input;
mod motion;
mod multiple;
mod number;
mod operations;
mod range;
mod review;
mod schema;
mod select;
mod sort;
pub use operations::TableHistory;
mod switch;
#[cfg(test)]
mod tests;
mod validation;
pub use schema::*;
use serde_json::{json, Value};
use std::collections::BTreeSet;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct FormTable {
    columns: std::sync::Arc<Vec<Column>>,
    rows: Vec<Value>,
    original: Vec<Value>,
    review: review::Review,
    paste_issue: Option<String>,
    watched: BTreeSet<u32>,
    previous: std::collections::BTreeMap<(u32, u32), Value>,
    disabled: BTreeSet<(u32, u32)>,
    switches: std::collections::BTreeMap<(u32, u32), motion::Transition>,
    panel_motion: motion::Transition,
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl FormTable {
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen(constructor))]
    pub fn new(columns: &str, rows: &str) -> Result<Self, String> {
        let columns: Vec<Column> =
            serde_json::from_str(columns).map_err(|e| format!("列配置无效：{e}"))?;
        let rows: Vec<Value> = serde_json::from_str(rows).map_err(|e| format!("数据无效：{e}"))?;
        if columns.is_empty() || rows.iter().any(|r| !r.is_object()) {
            return Err("请提供字段和对象行".into());
        }
        let mut props = BTreeSet::new();
        for c in &columns {
            c.check()?;
            c.check_path(&rows)?;
            if !props.insert(c.prop.as_str()) {
                return Err(format!("重复字段 {}", c.prop));
            }
        }
        for c in &columns {
            for (i, _) in c.prop.match_indices('.') {
                if props.contains(&c.prop[..i]) {
                    return Err(format!("父字段与子字段不能同时绑定 {}", c.prop));
                }
            }
        }
        Ok(Self {
            columns: std::sync::Arc::new(columns),
            original: rows.clone(),
            rows,
            review: Default::default(),
            paste_issue: None,
            watched: Default::default(),
            previous: Default::default(),
            disabled: BTreeSet::new(),
            panel_motion: Default::default(),
            switches: Default::default(),
        })
    }
    /// 仅在装载时将显示文本投影到独立的 Grid。第零行为列名，后续编辑只同步变化的格子。
    pub fn populate(&self, grid: &mut super::Grid) -> Result<(), String> {
        if grid.dimensions() != (self.row_count() + 1, self.column_count()) {
            return Err("表单与网格尺寸不匹配".into());
        }
        let mut labels = Vec::new();
        for (col, c) in self.columns.iter().enumerate() {
            let header = if c.required_mark() {
                format!("* {}", c.label)
            } else {
                c.label.clone()
            };
            labels.push((0, col as u32, header));
            for (i, row) in self.rows.iter().enumerate() {
                labels.push((i as u32 + 1, col as u32, c.format(c.read(row))));
            }
        }
        if labels
            .iter()
            .any(|(_, _, s)| s.contains(['\n', '\r', '\t']))
        {
            return Err("单行表格不支持换行或制表符".into());
        }
        // 单位独立于显示值，避免复制、编辑和数字解析时携带后缀。
        grid.set_column_units(&self.units_json())?;
        for (row, col, label) in labels {
            grid.edit(row, col, label);
            if row == 0 && self.columns[col as usize].required_mark() {
                // 7 专用于必填表头，正文即使以星号开头也不启用分色绘制。
                grid.set_control(row, col, 7);
            } else if row > 0 {
                grid.set_control(row, col, self.control(row - 1, col));
            }
        }
        Ok(())
    }
    pub fn row_count(&self) -> u32 {
        self.rows.len() as u32
    }
    pub fn column_count(&self) -> u32 {
        self.columns.len() as u32
    }
    pub fn units_json(&self) -> String {
        serde_json::to_string(&self.columns.iter().map(Column::unit).collect::<Vec<_>>()).unwrap()
    }
    pub fn columns_json(&self) -> String {
        serde_json::to_string(self.columns.as_ref()).unwrap()
    }
    /// 只传递编辑器需要的元数据，长选项列表始终留在核心。
    pub fn field_headers(&self) -> String {
        let headers = self
            .columns
            .iter()
            .map(|c| {
                let options = c.edit_props.as_ref().map(|e| &e.options);
                json!({
                    "label": c.label, "prop": c.prop, "required": c.required_mark(),
                    "placeholder": options.map(|o| &o.placeholder),
                    "filterable": options.map(|o| o.filterable),
                    "multiple": options.is_some_and(|o| o.multiple)
                })
            })
            .collect();
        Value::Array(headers).to_string()
    }
    pub fn data_json(&self) -> String {
        serde_json::to_string(&self.rows).unwrap()
    }
    pub fn row_json(&self, index: u32) -> Result<String, String> {
        Ok(self.row(index)?.to_string())
    }
    pub fn text(&self, index: u32, col: u32) -> Result<String, String> {
        let c = self.column(col)?;
        Ok(c.format(c.read(self.row(index)?)))
    }
    pub fn editable(&self, index: u32, col: u32) -> bool {
        self.row(index).is_ok_and(|r| r["__editable"] == true)
            && self.column(col).is_ok_and(|c| {
                c.edit_props
                    .as_ref()
                    .is_some_and(|e| !e.disabled && !e.options.disabled)
            })
            && !self.disabled.contains(&(index, col))
    }
    pub fn set_editable(&mut self, index: u32, editable: bool) -> Result<(), String> {
        self.row(index)?;
        self.switches.retain(|&(r, _), _| r != index);
        self.rows[index as usize]["__editable"] = editable.into();
        self.recheck_row(index);
        Ok(())
    }
    /// 宿主可按业务规则计算每行的禁用状态。静态禁用和只读行始终优先。
    pub fn set_disabled(&mut self, index: u32, col: u32, disabled: bool) -> Result<(), String> {
        self.row(index)?;
        self.column(col)?;
        self.switches.remove(&(index, col));
        if disabled {
            self.disabled.insert((index, col));
        } else {
            self.disabled.remove(&(index, col));
        }
        Ok(())
    }
    pub fn reset_row(&mut self, index: u32) -> Result<(), String> {
        self.row(index)?;
        self.switches.retain(|&(r, _), _| r != index);
        self.previous.retain(|&(i, _), _| i != index);
        self.rows[index as usize] = self.original[index as usize].clone();
        self.recheck_row(index);
        Ok(())
    }
    pub fn validate_detail(&self, index: Option<u32>) -> Result<String, String> {
        if let Some(i) = index {
            self.row(i)?;
        }
        Ok(Value::Array(self.errors(index)).to_string())
    }

    /// 预览供宿主执行自定义校验或异步保存。预览不修改数据，保存失败可以直接丢弃。
    pub fn preview(&self, index: u32, col: u32, text: &str) -> Result<String, String> {
        Ok(self.candidate(index, col, text)?.to_string())
    }
    pub fn edit(&mut self, index: u32, col: u32, text: &str) -> Result<String, String> {
        let next = self.candidate(index, col, text)?;
        let column = &self.columns[col as usize];
        let label = column.format(&next);
        self.write_cell(index, col, next);
        Ok(label)
    }
    /// 返回最近一次粘贴失败的实际字段，避免宿主将错误误报到选区起点。
    pub fn paste_issue(&self) -> Option<String> {
        self.paste_issue.clone()
    }

    /// 先暂存整个矩形的类型化数据。任一单元格只读、越界或校验失败时全部保留原值。
    pub fn paste(&mut self, index: u32, col: u32, tsv: &str) -> Result<String, String> {
        self.paste_issue = None;
        let lines = super::interaction::clipboard::parse(tsv)?;
        let mut changes = vec![];
        for (dy, line) in lines.iter().enumerate() {
            let row = index.checked_add(dy as u32).ok_or("超出行范围")?;
            for (dx, raw) in line.iter().enumerate() {
                let x = col.checked_add(dx as u32).ok_or("超出列范围")?;
                let value = self.candidate(row, x, raw).map_err(|e| {
                    self.paste_issue = Some(json!({"index":row,"col":x,"message":e}).to_string());
                    format!("第 {} 行第 {} 列：{e}", row as u64 + 1, x as u64 + 1)
                })?;
                changes.push((row, x, value));
            }
        }
        let mut result = vec![];
        for (row, col, value) in changes {
            let column = &self.columns[col as usize];
            result.push(json!([row, col, column.format(&value)]));
            self.write_cell(row, col, value);
        }
        Ok(Value::Array(result).to_string())
    }
}
impl FormTable {
    fn row(&self, index: u32) -> Result<&Value, String> {
        self.rows.get(index as usize).ok_or("行号越界".into())
    }
    fn column(&self, col: u32) -> Result<&Column, String> {
        self.columns.get(col as usize).ok_or("列号越界".into())
    }
    fn candidate(&self, index: u32, col: u32, text: &str) -> Result<Value, String> {
        if !self.editable(index, col) {
            return Err("该单元格不可编辑".into());
        }
        if text.contains(['\n', '\r', '\t']) {
            return Err("单元格内容不能包含换行或制表符".into());
        }
        let c = self.column(col)?;
        let value = c.parse(text)?;
        c.validate(&value)?;
        Ok(value)
    }
}
