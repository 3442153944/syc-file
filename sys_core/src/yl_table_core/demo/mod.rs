//! 独立验证页使用的确定性数据源，只随 yl_table_demo 编译。
//! 主线程读编辑初值和复制选区、各分区按需绘制都使用同一份规则，无需跨线程传输字符串数组。
mod form;
use super::{Grid, TableRenderer};
pub use form::demo_form;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

pub(super) fn value(row: u32, col: u32, progress: u32) -> String {
    match (row, col) {
        (0, 0..=4) => ["任务编号", "文件名称", "文件大小", "传输状态", "进度"][col as usize].into(),
        (0, c) => format!("字段 {}", c + 1),
        (r, 0) => format!("{r:05}"),
        (r, 1) => format!("文档 {r}.pdf"),
        (r, 2) => format!("{} MB", u64::from(r) * 12),
        (1, 3) => "传输中".into(),
        (_, 3) => "已完成".into(),
        (1, 4) => format!("{}.{:02}%", progress / 100, progress % 100),
        (_, 4) => "100%".into(),
        (r, c) => format!("R{} · C{}", r + 1, c + 1),
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub fn next_progress(progress: u32) -> u32 {
    (progress % 10001 + 17) % 10001
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl Grid {
    pub fn demo_text(&self, row: u32, col: u32, progress: u32) -> String {
        self.edited(row, col)
            .unwrap_or_else(|| value(row, col, progress))
    }

    pub fn demo_copy(&self, progress: u32) -> String {
        self.copy_with(|r, c| Ok::<_, std::convert::Infallible>(value(r, c, progress)))
            .unwrap()
    }

    #[cfg(target_arch = "wasm32")]
    pub fn draw_demo(
        &self,
        table: &mut super::bindings::web::WebTable,
        progress: u32,
        clip: &[u32],
    ) -> Result<(), JsValue> {
        self.paint_demo(&mut table.renderer, progress, clip)
            .map_err(JsValue::from_str)
    }
}

impl Grid {
    /// 直接在渲染器消费单元格时生成文本。只对未编辑的格子调用闭包，
    /// 跨屏跳转时省去预绘区的格式化，完整帧仍使用相同的缓存和排版路径。
    pub fn paint_demo(
        &self,
        renderer: &mut TableRenderer,
        progress: u32,
        clip: &[u32],
    ) -> Result<(), &'static str> {
        let [w, h] = self.cell_size();
        if renderer.cell_size() != [w, h] {
            return Err("视口单元格尺寸不匹配");
        }
        let region = match clip {
            [] => None,
            [left, top, right, bottom] => {
                Some((*left / w, *top / h, right.div_ceil(w), bottom.div_ceil(h)))
            }
            _ => return Err("预览区域必须包含四个边界坐标"),
        };
        self.paint_labels(renderer, true, |r, c| {
            if let Some((left, top, right, bottom)) = region {
                if c < left || r < top || c >= right || r >= bottom {
                    return Ok(String::new());
                }
            }
            Ok(value(r, c, progress))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn demo_copy_matches_edits_and_progress() {
        let mut grid = Grid::new(10000, 100, 200, 50).unwrap();
        assert_eq!(grid.demo_text(9999, 99, 0), "R10000 · C100");
        grid.select(0, 3, false);
        grid.select(1, 4, true);
        assert_eq!(grid.demo_copy(17), "传输状态\t进度\n传输中\t0.17%");
        grid.edit(1, 4, "手动进度".into());
        assert_eq!(grid.demo_copy(10000), "传输状态\t进度\n传输中\t手动进度");
    }
}
