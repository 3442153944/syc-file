//! 多选只改浮层草稿。确认时再次检查行权限和校验规则，避免展开后权限发生变化。
use super::{FormPanel, FormTable, Value};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

impl FormPanel {
    pub(super) fn toggle_choice(&mut self, text: &str, create: bool) -> Result<(), String> {
        if text.trim().is_empty() {
            return Err("请输入选项名称".into());
        }
        let o = &self.columns[self.col as usize]
            .edit_props
            .as_ref()
            .unwrap()
            .options;
        let value = super::super::select::parse(text, o)?;
        let mut items = self.selected.as_array().cloned().unwrap_or_default();
        if let Some(i) = items.iter().position(|v| *v == value) {
            if create {
                return Err("该选项已选中".into());
            }
            items.remove(i);
        } else {
            if let Some(limit) = o.max_count.filter(|&n| n > 0 && items.len() >= n) {
                return Err(format!("最多选择 {limit} 项"));
            }
            items.push(value);
        }
        self.selected = Value::Array(items);
        Ok(())
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl FormPanel {
    pub fn apply_multiple(&self, form: &mut FormTable) -> Result<String, String> {
        if !self.multiple
            || !std::sync::Arc::ptr_eq(&form.columns, &self.columns)
            || !form.editable(self.row, self.col)
        {
            return Err("当前多选不可提交".into());
        }
        let column = &self.columns[self.col as usize];
        column.validate(&self.selected)?;
        let label = column.format(&self.selected);
        form.write_cell(self.row, self.col, self.selected.clone());
        Ok(label)
    }
}
