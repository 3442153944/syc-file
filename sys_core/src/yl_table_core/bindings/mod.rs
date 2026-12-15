//! Web 绑定负责宿主数据源回调。原生使用者直接传入 Rust 闭包。
pub(super) mod web;
use super::Grid;
use wasm_bindgen::prelude::*;
fn read(source: &web_sys::js_sys::Function, row: u32, col: u32) -> Result<String, JsValue> {
    source
        .call2(&JsValue::NULL, &row.into(), &col.into())?
        .as_string()
        .ok_or("单元格数据源必须返回字符串".into())
}

#[wasm_bindgen]
impl Grid {
    pub fn copy_text(&self, source: &web_sys::js_sys::Function) -> Result<String, JsValue> {
        self.copy_with(|r, c| read(source, r, c))
    }

    pub fn draw(
        &self,
        table: &mut web::WebTable,
        source: &web_sys::js_sys::Function,
    ) -> Result<(), JsValue> {
        if table.renderer.cell_size() != self.cell_size() {
            return Err("视口单元格尺寸不匹配".into());
        }
        self.paint(&mut table.renderer, |r, c| read(source, r, c))
    }
}
