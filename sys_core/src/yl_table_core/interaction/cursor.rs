//! 指针配置属于表格实例。控件只返回命中区域，宿主负责将样式应用到窗口或画布。
use super::Grid;
use std::collections::BTreeMap;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

pub(crate) fn default_cursor(role: &str) -> &'static str {
    match role {
        "editor" => "text",
        "columnResize" => "col-resize",
        "rowResize" => "row-resize",
        "disabled" => "not-allowed",
        "pan" | "timeWheel" | "scrollbar" => "grab",
        "panning" | "timeDrag" | "listDrag" | "scrollbarDrag" => "grabbing",
        "action" | "clear" | "step" | "switch" | "select" | "date" | "option" | "day"
        | "calendarNav" | "shortcut" | "panelButton" => "pointer",
        _ => "default",
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl Grid {
    /// 整体替换本表的覆盖项，传入空对象恢复默认值。解析失败时保留已有配置。
    pub fn set_cursors(&mut self, json: &str) -> Result<(), String> {
        let mut styles: BTreeMap<String, String> =
            serde_json::from_str(json).map_err(|e| format!("指针配置需要字符串键值对，{e}"))?;
        styles.retain(|_, value| !value.trim().is_empty());
        self.cursors = styles;
        Ok(())
    }

    /// 文本和数字框在进入编辑前继承普通格指针，仍允许使用方分别覆盖。
    pub fn cursor_style(&self, role: &str) -> String {
        self.cursors
            .get(role)
            .or_else(|| match role {
                "input" | "number" => self.cursors.get("cell"),
                _ => None,
            })
            .cloned()
            .unwrap_or_else(|| default_cursor(role).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_overrides_are_local_and_replaceable() {
        let mut a = Grid::new(2, 2, 40, 40).unwrap();
        let b = Grid::new(2, 2, 40, 40).unwrap();
        a.set_cursors(r#"{"cell":"cell","switch":"help","number":"text","date":""}"#)
            .unwrap();
        assert_eq!(a.cursor_style("input"), "cell");
        assert_eq!(a.cursor_style("number"), "text");
        assert_eq!(a.cursor_style("selecting"), "default");
        assert_eq!(a.cursor_style("date"), "pointer");
        assert_eq!(b.cursor_style("cell"), "default");
        assert!(a.set_cursors(r#"{"switch":42}"#).is_err());
        assert_eq!(a.cursor_style("switch"), "help");
        a.set_cursors("{}").unwrap();
        assert_eq!(a.cursor_style("switch"), "pointer");
    }
}
