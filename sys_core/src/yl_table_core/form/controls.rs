//! 单元格控件的绘制标识和命中使用同一份配置。最高位标记禁用，低七位对应着色器图元。
use super::{number, FormTable, Kind};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl FormTable {
    pub fn control(&self, index: u32, col: u32) -> u8 {
        let (Ok(c), Ok(row)) = (self.column(col), self.row(index)) else {
            return 0;
        };
        let Some(e) = &c.edit_props else { return 0 };
        let kind = match e.kind {
            Kind::Input => 6,
            Kind::InputNumber => 1,
            Kind::Switch if c.read(row) == &e.options.active_value => 3,
            Kind::Switch => 2,
            Kind::Select => 4,
            Kind::Date => 5,
        };
        if self.editable(index, col) {
            kind
        } else {
            kind | 128
        }
    }

    /// 传入距离单元格右边缘的距离，单位是行高。键盘激活时传入负数。
    pub fn control_hit(&self, index: u32, col: u32, right: f64, vertical: f64) -> String {
        if !self.editable(index, col) {
            return "readonly".into();
        }
        let kind = self.control(index, col);
        match kind {
            1 if (0.0..0.7).contains(&right) => {
                if vertical < 0.5 {
                    "up"
                } else {
                    "down"
                }
            }
            1 => "number",
            2 | 3 => "toggle",
            4 => "select",
            5 => "date",
            _ => "text",
        }
        .into()
    }

    /// 只标识命中区域。同样使用手形的控件也可以由宿主独立配置。
    pub fn cell_cursor_role(&self, index: u32, col: u32, right: f64) -> String {
        match self.control(index, col) {
            128.. => "disabled",
            1 if (0.0..0.7).contains(&right) => "step",
            1 => "number",
            2 | 3 => "switch",
            4 => "select",
            5 => "date",
            6 => "input",
            _ => "cell",
        }
        .into()
    }

    pub fn cell_cursor(&self, index: u32, col: u32, right: f64) -> String {
        super::super::interaction::default_cursor(&self.cell_cursor_role(index, col, right)).into()
    }

    /// 返回清空按钮中心距右边缘的行高倍数。日期图标只在指针指向图标时转换。
    pub fn clear_position(
        &self,
        index: u32,
        col: u32,
        hovered: bool,
        focused: bool,
        over_icon: bool,
        filled: bool,
    ) -> f64 {
        if !self.can_clear(index, col) || !filled || !(hovered || focused) {
            return -1.;
        }
        match self.control(index, col) {
            4 | 6 => 0.35,
            5 if over_icon => 0.35,
            _ => -1.,
        }
    }

    fn can_clear(&self, index: u32, col: u32) -> bool {
        self.editable(index, col)
            && self.columns[col as usize]
                .edit_props
                .as_ref()
                .is_some_and(|e| e.kind != Kind::Switch && e.options.clearable)
    }
    /// 显式清空允许必填字段暂时为空，提交前仍由整表校验拦截。普通编辑和粘贴继续严格校验。
    pub fn clear_input(&mut self, index: u32, col: u32) -> Result<(), String> {
        if !self.can_clear(index, col) {
            return Err("该字段不能清空".into());
        }
        let c = &self.columns[col as usize];
        let empty = if c.edit_props.as_ref().unwrap().options.multiple {
            serde_json::json!([])
        } else {
            serde_json::Value::Null
        };
        self.write_cell(index, col, empty);
        Ok(())
    }
    pub fn format_input(&self, col: u32, text: &str) -> Result<String, String> {
        let Some(e) = &self.column(col)?.edit_props else {
            return Ok(text.into());
        };
        if e.kind == Kind::Input {
            if let Some(limit) = e.options.max_length {
                return Ok(text.chars().take(limit).collect());
            }
        }
        if e.kind != Kind::Date {
            return Ok(text.into());
        }
        let ty = e
            .options
            .kind
            .strip_prefix("old-")
            .unwrap_or(&e.options.kind);
        Ok(super::date::format_input(text, ty))
    }
    pub fn step_number(&mut self, index: u32, col: u32, up: bool) -> Result<String, String> {
        if self.control(index, col) != 1 {
            return Err("该单元格不能步进".into());
        }
        let c = &self.columns[col as usize];
        let o = &c.edit_props.as_ref().unwrap().options;
        let text = number::step(c.read(self.row(index)?), up, o);
        self.edit(index, col, &text)
    }
    pub fn toggle(&mut self, index: u32, col: u32) -> Result<String, String> {
        let kind = self.control(index, col);
        if !matches!(kind, 2 | 3) {
            return Err("该单元格不能切换".into());
        }
        let c = &self.columns[col as usize];
        let o = &c.edit_props.as_ref().unwrap().options;
        let next = if kind == 3 {
            &o.inactive_value
        } else {
            &o.active_value
        };
        c.validate(next)?;
        let label = c.format(next);
        self.write_cell(index, col, next.clone());
        Ok(label)
    }
}
