//! 所有交互都使用数据行列号。滚动只改变视口原点，不能改变选区或把编辑值
//! 写回当前恰好占用同一个屏幕位置的其他行。像素坐标统一采用画布物理像素。
pub(super) mod clipboard;
mod cursor;
mod layout;
#[cfg(test)]
mod layout_tests;
mod target;
pub(crate) use layout::{render::Decoration, Skin};
mod motion;
pub(crate) use cursor::default_cursor;
pub use motion::ScrollMotion;
use std::collections::BTreeMap;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

/// 可见单元格的标签底色和前景色，独立于选中和悬停时整行的配色。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellTag {
    pub background: [u8; 3],
    pub foreground: [u8; 3],
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct Grid {
    rows: u32,
    cols: u32,
    width: u32,
    height: u32,
    x: u32,
    y: u32,
    viewport: [u32; 2],
    geometry: Option<layout::Geometry>,
    child_weights: Option<Vec<u32>>,
    render_plan: layout::render::RenderPlan,
    column_units: Vec<String>,
    skin: Skin,
    revision: u64,
    anchor: (u32, u32),
    focus: (u32, u32),
    // 像素列表按行选择，不显示编辑表格默认的首格焦点框。
    pub(super) show_cell_focus: bool,
    pub(super) row_icons: std::sync::Arc<[u32]>,
    // 两种底色按数据行号交替，不为每个离屏行创建样式记录。
    pub(super) row_colors: [[u8; 3]; 2],
    // 初始内容由宿主按需提供。一百万个逻辑单元格只为实际修改的内容分配存储。
    // 控件标识与显示文本分开保存，复制时不会混入步进按钮或开关图标。
    cursors: BTreeMap<String, String>,
    errors: BTreeMap<(u32, u32), u32>,
    controls: BTreeMap<(u32, u32), u8>,
    cell_wraps: BTreeMap<(u32, u32), bool>,
    changes: BTreeMap<(u32, u32), String>,
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl Grid {
    /// 仅在重建后台绘制线程时同步稀疏编辑记录，避免长期保存每次粘贴的原始字符串。
    #[cfg(target_arch = "wasm32")]
    pub fn visit_edits(&self, visitor: &web_sys::js_sys::Function) -> Result<(), JsValue> {
        for (&(row, col), value) in &self.changes {
            visitor.call3(
                &JsValue::NULL,
                &row.into(),
                &col.into(),
                &JsValue::from_str(value),
            )?;
        }
        Ok(())
    }

    /// 行列总数和单格尺寸在本轮测试中固定，视口宽高由滚动事件传入。
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen(constructor))]
    pub fn new(rows: u32, cols: u32, width: u32, height: u32) -> Result<Grid, String> {
        if width == 0
            || height == 0
            || rows == 0
            || cols == 0
            || rows.checked_mul(height).is_none()
            || cols.checked_mul(width).is_none()
        {
            return Err("表格尺寸无效或超过像素坐标范围".into());
        }
        Ok(Self {
            rows,
            cols,
            width,
            height,
            x: 0,
            y: 0,
            geometry: None,
            child_weights: None,
            render_plan: Default::default(),
            column_units: vec![],
            skin: Default::default(),
            viewport: [width * cols, height * rows],
            revision: 0,
            anchor: (0, 0),
            focus: (0, 0),
            show_cell_focus: true,
            row_icons: Default::default(),
            row_colors: [[255; 3], [247, 249, 252]],
            cursors: BTreeMap::new(),
            errors: BTreeMap::new(),
            controls: BTreeMap::new(),
            cell_wraps: BTreeMap::new(),
            changes: BTreeMap::new(),
        })
    }

    /// 滚轮、触摸惯性、拖动滚动条都可能产生超过边界的偏移，统一夹在内容范围内。
    pub fn scroll_to(&mut self, x: u32, y: u32, view_width: u32, view_height: u32) {
        self.viewport = [view_width, view_height];
        let size = self.extent();
        self.x = x.min(size[0].saturating_sub(view_width));
        self.y = y.min(size[1].saturating_sub(view_height));
    }

    pub fn hit(&self, x: u32, y: u32) -> Vec<u32> {
        if let Some(g) = &self.geometry {
            let (r, c) = g.raw_hit(self, x, y);
            return self.root_cell(r, if r == 0 { g.header_hit(self, c, y) } else { c });
        }
        vec![
            (self.y.saturating_add(y) / self.height).min(self.rows - 1),
            (self.x.saturating_add(x) / self.width).min(self.cols - 1),
        ]
    }

    /// 返回带符号的画布坐标。首行或首列只有一部分可见时，起点可能在视口之外。
    pub fn position(&self, row: u32, col: u32) -> Vec<f64> {
        if self.geometry.is_some() {
            let b = self.cell_box(row, col);
            return vec![b[0] as f64, b[1] as f64];
        }
        vec![
            col as f64 * self.width as f64 - self.x as f64,
            row as f64 * self.height as f64 - self.y as f64,
        ]
    }

    pub fn select(&mut self, row: u32, col: u32, extend: bool) {
        self.focus = (row.min(self.rows - 1), col.min(self.cols - 1));
        if self.geometry.is_some() {
            let v = self.root_cell(self.focus.0, self.focus.1);
            self.focus = (v[0], v[1]);
        }
        if !extend {
            self.anchor = self.focus;
        }
    }

    /// 保留拖动方向，便于 Shift 连选和键盘导航从活动端继续。
    pub fn selection(&self) -> Vec<u32> {
        vec![self.anchor.0, self.anchor.1, self.focus.0, self.focus.1]
    }

    pub fn edit(&mut self, row: u32, col: u32, text: String) -> bool {
        if row >= self.rows || col >= self.cols || text.contains(['\n', '\r', '\t']) {
            return false;
        }
        if let Some(g) = &mut self.geometry {
            if g.invalidate(row, col) {
                self.revision = self.revision.wrapping_add(1)
            }
        }
        self.changes.insert((row, col), text);
        true
    }

    /// 错误标记使用数据行列号，颜色格式为 0xRRGGBB。清除标记不修改单元格值或控件。
    pub fn set_error(&mut self, row: u32, col: u32, color: Option<u32>) {
        if row >= self.rows || col >= self.cols {
            return;
        }
        if self.geometry.is_some() {
            self.revision = self.revision.wrapping_add(1)
        }
        if let Some(rgb) = color {
            self.errors.insert((row, col), rgb & 0xffffff);
        } else {
            self.errors.remove(&(row, col));
        }
    }

    pub fn error_color(&self, row: u32, col: u32) -> Option<u32> {
        self.errors.get(&(row, col)).copied()
    }

    pub fn control_kind(&self, row: u32, col: u32) -> u8 {
        self.controls.get(&(row, col)).copied().unwrap_or_default()
    }

    pub fn set_control(&mut self, row: u32, col: u32, kind: u8) {
        if row >= self.rows || col >= self.cols {
            return;
        }
        if kind == 0 {
            self.controls.remove(&(row, col));
        } else {
            self.controls.insert((row, col), kind);
        }
    }

    pub fn edited(&self, row: u32, col: u32) -> Option<String> {
        self.changes.get(&(row, col)).cloned()
    }

    /// 剪贴板使用电子表格通用的制表符和换行符。只移除末尾一组换行，
    /// 保留最后一列空值。先校验整个矩形，越界或列数不齐时不做部分写入。
    pub fn paste(&mut self, tsv: &str) -> Result<u32, String> {
        let data = clipboard::parse(tsv)?;
        let (r, c, _, _) = self.range();
        let (rows, cols) = (data.len(), data[0].len());
        self.check_area(rows, cols)?;
        for (dy, line) in data.into_iter().enumerate() {
            for (dx, value) in line.into_iter().enumerate() {
                self.edit(r + dy as u32, c + dx as u32, value);
            }
        }
        self.anchor = (r, c);
        self.focus = (r + rows as u32 - 1, c + cols as u32 - 1);
        Ok((rows * cols) as u32)
    }
}

impl Grid {
    pub(crate) fn dimensions(&self) -> (u32, u32) {
        (self.rows, self.cols)
    }
    pub fn cell_size(&self) -> [u32; 2] {
        [self.width, self.height]
    }

    fn range(&self) -> (u32, u32, u32, u32) {
        let ((r, c), (y, x)) = (self.anchor, self.focus);
        (r.min(y), c.min(x), r.max(y), c.max(x))
    }

    /// 复制从选区左上角按行读取，与框选方向无关。未编辑的格从数据源取值。
    pub fn copy_with<E>(
        &self,
        mut source: impl FnMut(u32, u32) -> Result<String, E>,
    ) -> Result<String, E> {
        let (top, left, bottom, right) = self.range();
        let mut out = String::new();
        for row in top..=bottom {
            if row != top {
                out.push('\n');
            }
            for col in left..=right {
                if col != left {
                    out.push('\t');
                }
                let initial;
                let value = if let Some(stored) = self.changes.get(&(row, col)) {
                    stored.as_str()
                } else {
                    initial = source(row, col)?;
                    initial.as_str()
                };
                if value.contains(['"', '\n', '\r', '\t']) {
                    out.push('"');
                    out.push_str(&value.replace('"', "\"\""));
                    out.push('"');
                } else {
                    out.push_str(value)
                }
            }
        }
        Ok(out)
    }

    /// 屏幕槽位随滚动复用。首尾残缺单元格也需要提交，越界的像素由 GPU 裁剪。
    pub fn paint<E>(
        &self,
        renderer: &mut super::TableRenderer,
        source: impl FnMut(u32, u32) -> Result<String, E>,
    ) -> Result<(), E> {
        self.paint_labels(renderer, false, source)
    }

    /// 仅当数据源使用不依赖数字两侧字距的固定格式时启用数字片段复用。
    /// 用户编辑值即使看起来像编号，也按完整文字排版。
    pub fn paint_labels<E>(
        &self,
        renderer: &mut super::TableRenderer,
        numeric: bool,
        source: impl FnMut(u32, u32) -> Result<String, E>,
    ) -> Result<(), E> {
        self.paint_target(&mut target::Target::Gpu(renderer), numeric, source)
    }
    fn paint_target<E>(
        &self,
        renderer: &mut target::Target,
        numeric: bool,
        source: impl FnMut(u32, u32) -> Result<String, E>,
    ) -> Result<(), E> {
        self.paint_with_tags(renderer, numeric, source, |_, _, _| None)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn paint_tagged<E>(
        &self,
        renderer: &mut super::TableRenderer,
        source: impl FnMut(u32, u32) -> Result<String, E>,
        tag: impl Fn(u32, u32, &str) -> Option<CellTag>,
    ) -> Result<(), E> {
        self.paint_with_tags(&mut target::Target::Gpu(renderer), false, source, tag)
    }

    fn paint_with_tags<E>(
        &self,
        renderer: &mut target::Target,
        numeric: bool,
        mut source: impl FnMut(u32, u32) -> Result<String, E>,
        tag: impl Fn(u32, u32, &str) -> Option<CellTag>,
    ) -> Result<(), E> {
        let [w, h] = match renderer {
            target::Target::Gpu(g) => g.size(),
            _ => self.viewport,
        };
        if let target::Target::Gpu(renderer) = renderer {
            renderer.origin = if self.geometry.is_some() {
                [0, 0]
            } else {
                [self.y / self.height, self.x / self.width]
            };
            renderer.use_skin(
                &self.skin,
                self.geometry
                    .as_ref()
                    .map(|_| (self.x, self.y, self.revision)),
            );
        }
        if let Some(g) = &self.geometry {
            g.paint_headers(self, renderer);
            g.paint_children(self, renderer);
            return self.visit_boxes(|r, c, b| {
                if g.children.inline(r, c) {
                    return Ok(());
                }
                let (text, split) = if let Some(value) = self.edited(r, c) {
                    (value, false)
                } else {
                    (source(r, c)?, numeric)
                };
                self.paint_one(renderer, r, c, r, c, text, split, b, &tag);
                Ok(())
            });
        }
        let (r0, c0) = (self.y / self.height, self.x / self.width);
        let (dx, dy) = (self.x % self.width, self.y % self.height);
        if let target::Target::Gpu(g) = renderer {
            g.set_offset(dx, dy);
        }
        for i in 0..(h + dy).div_ceil(self.height) {
            for j in 0..(w + dx).div_ceil(self.width) {
                let (r, c) = (r0 + i, c0 + j);
                let mut split = false;
                let text = if r >= self.rows || c >= self.cols {
                    String::new()
                } else if let Some(value) = self.edited(r, c) {
                    value
                } else {
                    split = numeric;
                    source(r, c)?
                };
                self.paint_one(
                    renderer,
                    i,
                    j,
                    r,
                    c,
                    text,
                    split,
                    [
                        (j * self.width) as i32 - dx as i32,
                        (i * self.height) as i32 - dy as i32,
                        self.width as i32,
                        self.height as i32,
                        0,
                        0,
                        w as i32,
                        h as i32,
                    ],
                    &tag,
                );
            }
        }
        Ok(())
    }
    fn paint_one(
        &self,
        renderer: &mut target::Target,
        i: u32,
        j: u32,
        r: u32,
        c: u32,
        text: String,
        split: bool,
        b: [i32; 8],
        tag: &impl Fn(u32, u32, &str) -> Option<CellTag>,
    ) {
        let (top, left, bottom, right) = self.range();
        let inside = (top..=bottom).contains(&r) && (left..=right).contains(&c);
        let mut background = if inside && self.anchor != self.focus {
            [230, 241, 255]
        } else if r == 0 {
            [239, 243, 249]
        } else {
            self.row_colors[((r - 1) % 2) as usize]
        };
        let mut text = text;
        let mut decoration = self.decoration(
            r,
            c,
            b,
            &mut text,
            &mut background,
            inside && self.anchor != self.focus,
        );
        let kind = if decoration.takeover {
            0
        } else {
            self.control_kind(r, c)
        };
        // 显式装饰和控件优先，状态标签不覆盖进度条、打勾或原有图层。
        if r != 0 && kind == 0 && decoration.progress.is_none()
            && decoration.tag[3] == 0 && !text.is_empty()
        {
            if let Some(tag) = tag(r, c, &text) {
                let [red, green, blue] = tag.background;
                decoration.tag = [red, green, blue, 255];
                decoration.ink = Some(tag.foreground);
            }
        }
        renderer.set_box(
            i,
            j,
            super::Cell { text, background },
            split,
            kind,
            self.error_color(r, c),
            b,
            self.show_cell_focus && self.focus == (r, c),
            self.alignment(r, c, kind),
            decoration,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hit_and_edit_survive_scroll() {
        let mut grid = Grid::new(10000, 100, 200, 50).unwrap();
        grid.scroll_to(245, 109, 1200, 600);
        assert_eq!(grid.position(2, 1), [-45., -9.]);
        assert_eq!(grid.hit(154, 40), [2, 1]);
        assert_eq!(grid.hit(155, 41), [3, 2]);
        grid.select(3, 2, false);
        assert!(grid.edit(3, 2, "中文".into()));
        grid.scroll_to(u32::MAX, u32::MAX, 1200, 600);
        assert_eq!(grid.hit(1199, 599), [9999, 99]);
        assert_eq!(grid.selection(), [3, 2, 3, 2]);
        assert_eq!(grid.edited(3, 2).as_deref(), Some("中文"));
    }

    #[test]
    fn clipboard_reverse_selection_and_atomic_paste() {
        let mut grid = Grid::new(10, 10, 200, 50).unwrap();
        grid.select(4, 5, false);
        grid.select(3, 4, true);
        let data = |r, c| Ok::<_, ()>(format!("{r}-{c}"));
        assert_eq!(grid.copy_with(data).unwrap(), "3-4\t3-5\n4-4\t4-5");
        assert_eq!(grid.paste("甲\t\r\n乙\t丙\r\n"), Ok(4));
        assert_eq!(grid.copy_with(data).unwrap(), "甲\t\n乙\t丙");
        assert!(grid.paste("坏\t数据\n少列").is_err());
        assert_eq!(grid.edited(3, 4).as_deref(), Some("甲"));
        grid.select(9, 9, false);
        assert!(grid.paste("越\t界").is_err());
        assert_eq!(grid.edited(9, 9), None);
    }
}
