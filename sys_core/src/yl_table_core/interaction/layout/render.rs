//! 自定义内容按逻辑位置保存。布局更新只改变绘制矩形，业务原文、编辑值和剪贴板保持独立。
use super::{rgb, Grid};
use serde::Deserialize;
use std::collections::BTreeMap;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[derive(Deserialize, Clone, Copy)]
#[serde(try_from = "String")]
struct Color([u8; 3]);
impl TryFrom<String> for Color {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        rgb(Some(s), [0; 3]).map(Self)
    }
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Fill {
    Solid(Color),
    Paint {
        from: Option<Color>,
        to: Option<Color>,
        #[serde(default)]
        angle: f32,
        #[serde(default)]
        image: u32,
    },
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Style {
    unit: Option<String>,
    takeover: Option<bool>,
    progress: Option<f32>,
    background: Option<Fill>,
    color: Option<Color>,
    text: Option<String>,
    tag: Option<Color>,
    image: Option<u32>,
    size: Option<u32>,
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Updates {
    table: Option<Style>,
    rows: BTreeMap<u32, Style>,
    columns: BTreeMap<u32, Style>,
    cells: Vec<(u32, u32, Style)>,
}
#[derive(Default)]
pub(in crate::yl_table_core::interaction) struct RenderPlan {
    table: Style,
    rows: BTreeMap<u32, Style>,
    columns: BTreeMap<u32, Style>,
    cells: BTreeMap<(u32, u32), Style>,
}
/// 颜色与纹理编号直接传给 GPU。uv 保存所在背景区域中的起点和跨度。
#[derive(serde::Serialize, Clone, Default, PartialEq)]
pub(crate) struct Decoration {
    pub unit: String,
    pub takeover: bool,
    pub expansion: Option<bool>,
    pub progress: Option<f32>,
    pub ink: Option<[u8; 3]>,
    pub end: [u8; 4],
    pub uv: [f32; 4],
    pub params: [f32; 4],
    pub tag: [u8; 4],
    pub size: u32,
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl Grid {
    /// 表单列定义是基础单位，Render 可逐格覆盖，空字符串表示显式取消。
    pub fn set_column_units(&mut self, json: &str) -> Result<(), String> {
        let units: Vec<String> = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if units.len() > self.cols as usize || units.iter().any(|v| v.contains(['\r', '\n', '\t']))
        {
            return Err("单位配置越界或包含非法换行".into());
        }
        self.column_units = units;
        Ok(())
    }
    pub fn cell_unit(&self, row: u32, col: u32) -> String {
        if row == 0 || row >= self.rows || col >= self.cols {
            return String::new();
        }
        let p = &self.render_plan;
        [
            p.cells.get(&(row, col)),
            p.columns.get(&col),
            p.rows.get(&row),
            Some(&p.table),
        ]
        .into_iter()
        .flatten()
        .find_map(|s| s.unit.as_ref())
        .or_else(|| self.column_units.get(col as usize))
        .cloned()
        .unwrap_or_default()
    }
    /// 由渲染器接管的格子不再打开默认编辑器。普通样式不会改变控件行为。
    pub fn is_taken_over(&self, row: u32, col: u32) -> bool {
        if self
            .geometry
            .as_ref()
            .is_some_and(|g| g.children.inline(row, col))
        {
            return true;
        }
        let p = &self.render_plan;
        [
            p.cells.get(&(row, col)),
            p.columns.get(&col),
            p.rows.get(&row),
            Some(&p.table),
        ]
        .into_iter()
        .flatten()
        .find_map(|s| s.takeover)
        .unwrap_or(false)
    }
    /// 先检查整批配置，再替换或增量更新。增量中的空样式清除对应位置的覆盖。
    pub fn set_render(&mut self, json: &str, replace: bool) -> Result<(), String> {
        let patch: Updates = serde_json::from_str(json).map_err(|e| format!("渲染配置错误 {e}"))?;
        if patch.rows.keys().any(|&r| r >= self.rows)
            || patch.columns.keys().any(|&c| c >= self.cols)
            || patch
                .cells
                .iter()
                .any(|(r, c, _)| *r >= self.rows || *c >= self.cols)
        {
            return Err("渲染位置越界".into());
        }
        for s in patch
            .table
            .iter()
            .chain(patch.rows.values())
            .chain(patch.columns.values())
            .chain(patch.cells.iter().map(|v| &v.2))
        {
            if s.unit
                .as_ref()
                .is_some_and(|u| u.contains(['\r', '\n', '\t']))
            {
                return Err("单位必须为单行文本".into());
            }
            if s.text
                .as_ref()
                .is_some_and(|s| s.contains(['\r', '\n', '\t']))
                || s.size.is_some_and(|v| v > 4096)
            {
                return Err("渲染文本须为单行，图片尺寸不得超过 4096".into());
            }
        }
        if replace {
            self.render_plan = Default::default()
        }
        let p = &mut self.render_plan;
        if let Some(s) = patch.table {
            p.table = s
        }
        p.rows.extend(patch.rows);
        p.columns.extend(patch.columns);
        for (r, c, s) in patch.cells {
            p.cells.insert((r, c), s);
        }
        Ok(())
    }
}
impl Grid {
    pub(in crate::yl_table_core::interaction) fn decoration(
        &self,
        r: u32,
        c: u32,
        b: [i32; 8],
        text: &mut String,
        base: &mut [u8; 3],
        selected: bool,
    ) -> Decoration {
        let p = &self.render_plan;
        let mut d = Decoration::default();
        // 标题占第 0 行。只给可见数据行的首列取图层，显式单元格样式仍可覆盖。
        if c == 0 && r > 0 {
            if let Some(&icon) = self.row_icons.get((r - 1) as usize) {
                d.params[3] = icon as f32;
            }
        }
        let mut fill = None;
        let mut label = None;
        for (scope, style) in [
            Some(&p.table),
            p.rows.get(&r),
            p.columns.get(&c),
            p.cells.get(&(r, c)),
        ]
        .into_iter()
        .enumerate()
        {
            let Some(s) = style else { continue };
            if let Some(t) = s.takeover {
                d.takeover = t
            }
            if let Some(v) = s.progress {
                d.progress = Some(v.clamp(0., 1.))
            }
            if let Some(bg) = &s.background {
                fill = Some((scope, bg))
            }
            if let Some(color) = s.color {
                d.ink = Some(color.0)
            }
            if let Some(color) = s.tag {
                let [r, g, b] = color.0;
                d.tag = [r, g, b, 255]
            }
            if let Some(i) = s.image {
                d.params[3] = i as f32
            }
            if let Some(size) = s.size {
                d.size = size
            }
            if let Some(value) = &s.text {
                label = Some(value)
            }
        }
        if let Some(value) = label {
            text.clone_from(value)
        }
        if !text.is_empty() && d.progress.is_none() {
            d.unit = self.cell_unit(r, c)
        }
        if selected {
            return d;
        }
        if let Some((scope, fill)) = fill {
            match fill {
                Fill::Solid(color) => *base = color.0,
                Fill::Paint {
                    from,
                    to,
                    angle,
                    image,
                } => {
                    *base = from.map_or([255; 3], |v| v.0);
                    let [a, b1, c1] = to.map_or(*base, |v| v.0);
                    d.end = [a, b1, c1, 255];
                    let (sin, cos) = angle.to_radians().sin_cos();
                    let norm = sin.abs() + cos.abs();
                    d.params[0] = cos / norm;
                    d.params[1] = sin / norm;
                    d.params[2] = *image as f32;
                    // 使用内容空间坐标计算连续渐变，跨固定列、跨离屏分区均不从头开始。
                    let (x, y, w, h) = if let Some(g) = &self.geometry {
                        (g.x.at(g.visual(c)), g.y.at(r), g.x.total(), g.y.total())
                    } else {
                        (
                            c.saturating_mul(self.width),
                            r.saturating_mul(self.height),
                            self.width * self.cols,
                            self.height * self.rows,
                        )
                    };
                    d.uv = [0., 0., 1., 1.];
                    if scope == 0 || scope == 1 {
                        d.uv[0] = x as f32 / w as f32;
                        d.uv[2] = b[2] as f32 / w as f32
                    }
                    if let Some(edges) = &self.child_weights {
                        // 子表列宽按权重分配，整行背景从同一权重坐标取样。
                        if scope <= 1 {
                            let sum = *edges.last().unwrap() as f32;
                            d.uv[0] = edges[c as usize] as f32 / sum;
                            d.uv[2] = (edges[c as usize + 1] - edges[c as usize]) as f32 / sum;
                        }
                    }
                    if scope == 0 || scope == 2 {
                        d.uv[1] = y as f32 / h as f32;
                        d.uv[3] = if self.child_weights.is_some() {
                            1. / self.rows as f32
                        } else {
                            b[3] as f32 / h as f32
                        }
                    }
                }
            }
        }
        d
    }
}
