//! 布局参数用逻辑像素，构造时统一转换为设备像素。等宽等高时不分配逐行索引。
mod alignment;
mod headers;
pub(super) mod render;
mod resize;
mod subtable;
use super::Grid;
use serde::Deserialize;
use std::{cell::OnceCell, collections::BTreeMap};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Skin {
    alignment: alignment::Alignment,
    pub star: [u8; 3],
    pub line: [u8; 3],
    pub focus: [u8; 3],
    pub stroke: u32,
    pub outer: [u32; 2],
    pub gap: u32,
    pub radius: u32,
    pub padding: u32,
    pub unit: u32,
    pub arrows: [Vec<u8>; 2],
}
impl Default for Skin {
    fn default() -> Self {
        Self {
            alignment: Default::default(),
            star: [220, 38, 38],
            line: [222, 229, 239],
            focus: [37, 99, 235],
            stroke: 1,
            outer: [0, 0],
            gap: 3,
            radius: 4,
            padding: 9,
            unit: 1,
            arrows: Default::default(),
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Options {
    expand_rows: BTreeMap<u32, bool>,
    subtables: Vec<subtable::Spec>,
    wrap: Option<bool>,
    align: Option<alignment::Horizontal>,
    vertical_align: Option<alignment::Vertical>,
    column_alignments: BTreeMap<u32, alignment::Style>,
    cell_alignments: Vec<alignment::Override>,
    star_color: Option<String>,
    border_color: Option<String>,
    focus_color: Option<String>,
    border: Option<bool>,
    border_width: Option<f64>,
    cell_gap: Option<f64>,
    cell_radius: Option<f64>,
    gap: Option<f64>,
    radius: Option<f64>,
    padding: Option<f64>,
    arrow_alpha: [Vec<u8>; 2],
    arrow_masks: [[u32; 8]; 2],
    column_widths: BTreeMap<u32, f64>,
    row_heights: BTreeMap<u32, f64>,
    sticky_header: bool,
    header_groups: Vec<headers::Group>,
    header_heights: BTreeMap<u32, f64>,
    fixed_left: Vec<u32>,
    fixed_right: Vec<u32>,
    merges: Vec<Rule>,
}
fn rgb(s: Option<String>, default: [u8; 3]) -> Result<[u8; 3], String> {
    let Some(s) = s else { return Ok(default) };
    let n = s
        .strip_prefix('#')
        .filter(|s| s.len() == 6 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .and_then(|v| u32::from_str_radix(v, 16).ok())
        .ok_or("颜色应为 #RRGGBB")?;
    Ok([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

#[derive(Deserialize, Clone, Copy)]
struct Span {
    row: u32,
    col: u32,
    #[serde(default = "one")]
    rows: u32,
    #[serde(default = "one")]
    cols: u32,
}
fn one() -> u32 {
    1
}
#[derive(Deserialize)]
struct Condition {
    column: u32,
    equals: String,
}
#[derive(Deserialize)]
struct Rule {
    #[serde(flatten)]
    range: Span,
    #[serde(default, rename = "groupBy")]
    group: Vec<u32>,
    #[serde(default)]
    when: Option<Condition>,
}

struct Axis {
    // 固定展开栏只占视觉空间，业务列号和表单字段下标保持一致。
    start: u32,
    ends: Vec<u32>,
    base: u32,
    count: u32,
}
impl Axis {
    fn new(
        count: u32,
        base: u32,
        sizes: &BTreeMap<u32, f64>,
        order: &[u32],
        scale: f64,
    ) -> Result<Self, String> {
        let mut ends = vec![];
        if !sizes.is_empty() {
            if sizes.keys().any(|&v| v >= count) {
                return Err("行高或列宽下标越界".into());
            }
            let mut sum = 0u32;
            for i in 0..count {
                let index = order.get(i as usize).copied().unwrap_or(i);
                let length = sizes
                    .get(&index)
                    .map(|v| (v * scale).round() as u32)
                    .unwrap_or(base);
                if !(12..=16384).contains(&length) {
                    return Err("行高或列宽超出范围".into());
                }
                sum = sum.checked_add(length).ok_or("布局尺寸溢出")?;
                ends.push(sum);
            }
        }
        Ok(Self {
            start: 0,
            base,
            count,
            ends,
        })
    }
    fn at(&self, i: u32) -> u32 {
        self.start
            + if i == 0 {
                0
            } else if self.ends.is_empty() {
                i * self.base
            } else {
                self.ends[i as usize - 1]
            }
    }
    fn find(&self, p: u32) -> u32 {
        let p = p.saturating_sub(self.start);
        (if self.ends.is_empty() {
            p / self.base
        } else {
            self.ends.partition_point(|&end| end <= p) as u32
        })
        .min(self.count - 1)
    }
    fn total(&self) -> u32 {
        self.at(self.count)
    }
}

pub(super) struct Geometry {
    hover_expansion: u32,
    expand_rows: BTreeMap<u32, bool>,
    pub(super) children: subtable::Children,
    x: Axis,
    y: Axis,
    order: Vec<u32>,
    rank: Vec<u32>,
    left: u32,
    right: u32,
    top: u32,
    rules: Vec<Rule>,
    headers: headers::Headers,
    // 按列存储合并起点，长区间无须为每个被覆盖的单元格分配对象。
    spans: OnceCell<BTreeMap<(u32, u32), Span>>,
}
impl Geometry {
    fn visual(&self, c: u32) -> u32 {
        self.rank.get(c as usize).copied().unwrap_or(c)
    }
    fn logical(&self, c: u32) -> u32 {
        self.order.get(c as usize).copied().unwrap_or(c)
    }
    fn band(&self, c: u32) -> u8 {
        let p = self.x.at(self.visual(c));
        if p < self.left {
            0
        } else if p >= self.x.total() - self.right {
            2
        } else {
            1
        }
    }
    fn new(grid: &Grid, mut o: Options, scale: f64) -> Result<Self, String> {
        let mut order = vec![];
        let mut rank = vec![];
        if !o.fixed_left.is_empty() || !o.fixed_right.is_empty() {
            let mut used = std::collections::BTreeSet::new();
            for &c in o.fixed_left.iter().chain(&o.fixed_right) {
                if c >= grid.cols || !used.insert(c) {
                    return Err("固定列重复或越界".into());
                }
            }
            order.extend(&o.fixed_left);
            order.extend((0..grid.cols).filter(|i| !used.contains(i)));
            order.extend(&o.fixed_right);
            rank = vec![0; order.len()];
            for (i, &c) in order.iter().enumerate() {
                rank[c as usize] = i as u32
            }
        }
        let headers = headers::Headers::new(grid, &mut o, scale)?;
        let children = subtable::Children::build(grid, &mut o, scale)?;
        let mut x = Axis::new(grid.cols, grid.width, &o.column_widths, &order, scale)?;
        if !o.expand_rows.is_empty() {
            if o.expand_rows.keys().any(|&r| r == 0 || r >= grid.rows) {
                return Err("展开行越界".into());
            }
            let width = (40. * scale).round() as u32;
            x.total().checked_add(width).ok_or("展开列宽度溢出")?;
            x.start = width;
        }
        let y = Axis::new(grid.rows, grid.height, &o.row_heights, &[], scale)?;
        let left = x.at(o.fixed_left.len() as u32);
        let right = x.total() - x.at(grid.cols - o.fixed_right.len() as u32);
        let top = if o.sticky_header { y.at(1) } else { 0 };
        let g = Self {
            hover_expansion: 0,
            expand_rows: o.expand_rows,
            children,
            x,
            y,
            order,
            rank,
            left,
            right,
            top,
            rules: o.merges,
            headers,
            spans: OnceCell::new(),
        };
        for (i, rule) in g.rules.iter().enumerate() {
            let s = rule.range;
            if s.rows == 0
                || s.cols == 0
                || s.rows > grid.rows.saturating_sub(s.row)
                || s.cols > grid.cols.saturating_sub(s.col)
                || rule.group.iter().any(|&c| c >= grid.cols)
                || rule.when.as_ref().is_some_and(|v| v.column >= grid.cols)
            {
                return Err("合并范围或条件列越界".into());
            }
            if (s.row == 0 && s.rows > 1 && top > 0)
                || (s.col..s.col + s.cols).any(|c| {
                    g.band(c) != g.band(s.col) || g.visual(c) != g.visual(s.col) + (c - s.col)
                })
            {
                return Err("合并范围不能跨越固定区域或不连续列".into());
            }
            for prev in &g.rules[..i] {
                let p = prev.range;
                if s.row < p.row + p.rows
                    && p.row < s.row + s.rows
                    && s.col < p.col + p.cols
                    && p.col < s.col + s.cols
                {
                    return Err("合并范围重叠".into());
                }
            }
        }
        g.headers.check(&g)?;
        Ok(g)
    }

    pub(super) fn invalidate(&mut self, row: u32, col: u32) -> bool {
        if self.rules.iter().any(|r| {
            row >= r.range.row
                && row < r.range.row + r.range.rows
                && (r.group.contains(&col) || r.when.as_ref().is_some_and(|w| w.column == col))
        }) {
            return self.spans.take().is_some();
        }
        false
    }
    fn span(&self, grid: &Grid, r: u32, c: u32) -> Span {
        let entries = self.spans.get_or_init(|| {
            let mut entries = BTreeMap::new();
            let value = |row, col| {
                grid.changes
                    .get(&(row, col))
                    .map(String::as_str)
                    .unwrap_or("")
            };
            for rule in &self.rules {
                let s = rule.range;
                let mut start = s.row;
                let end = s.row + s.rows;
                while start < end {
                    let allowed = |row| {
                        rule.when
                            .as_ref()
                            .is_none_or(|w| value(row, w.column) == w.equals)
                    };
                    if !allowed(start) {
                        start += 1;
                        continue;
                    }
                    let mut stop = start + 1;
                    if rule.group.is_empty() && rule.when.is_none() {
                        stop = end
                    } else {
                        while stop < end
                            && allowed(stop)
                            && rule.group.iter().all(|&col| {
                                !value(start, col).is_empty()
                                    && value(start, col) == value(stop, col)
                            })
                        {
                            stop += 1
                        }
                    }
                    if stop - start > 1 || s.cols > 1 {
                        for col in s.col..s.col + s.cols {
                            entries.insert(
                                (col, start),
                                Span {
                                    row: start,
                                    rows: stop - start,
                                    ..s
                                },
                            );
                        }
                    }
                    start = stop;
                }
            }
            entries
        });
        if let Some((_, s)) = entries.range((c, 0)..=(c, r)).next_back() {
            // 错误字段必须能单独定位和编辑，修正后自动恢复原合并范围。
            if r < s.row + s.rows
                && !grid
                    .errors
                    .range((s.row, 0)..(s.row + s.rows, 0))
                    .any(|(&(_, col), _)| col >= s.col && col < s.col + s.cols)
            {
                return *s;
            }
        }
        Span {
            row: r,
            col: c,
            rows: 1,
            cols: 1,
        }
    }
    fn pins(&self, grid: &Grid) -> [u32; 3] {
        // 窄屏留出滚动区域，避免固定列完全遮住中间内容。
        let [w, h] = grid.viewport;
        let (l, r) = if self.left + self.right >= w {
            (self.x.start.min(w), 0)
        } else {
            (self.left, self.right)
        };
        [l, r, if self.top >= h { 0 } else { self.top }]
    }
    pub(super) fn raw_hit(&self, grid: &Grid, x: u32, y: u32) -> (u32, u32) {
        let [l, r, t] = self.pins(grid);
        let right = grid.viewport[0] - r;
        let px = if x < l {
            x
        } else if r > 0 && x >= right {
            (self.x.total() - r).saturating_add(x - right)
        } else {
            grid.x.saturating_add(x)
        };
        let py = if y < t { y } else { grid.y.saturating_add(y) };
        (self.y.find(py), self.logical(self.x.find(px)))
    }
    pub(super) fn rect(&self, grid: &Grid, r: u32, c: u32) -> [i32; 8] {
        let span = self.span(grid, r, c);
        let [l, r, t] = self.pins(grid);
        let [vw, vh] = grid.viewport;
        let i = self.visual(span.col);
        let (x, y) = (self.x.at(i), self.y.at(span.row));
        let w = self.x.at(i + span.cols) - x;
        let offset = if span.row == 0 {
            self.headers.leaf_top(span.col)
        } else {
            0
        };
        let h = self.y.at(span.row + span.rows)
            - y
            - offset
            - self.children.extra(span.row + span.rows - 1);
        let (px, left, right) = if x < l {
            (x as i64, 0, l)
        } else if r > 0 && x >= self.x.total() - r {
            (vw as i64 + x as i64 - self.x.total() as i64, vw - r, vw)
        } else {
            (x as i64 - grid.x as i64, l, vw - r)
        };
        let (py, top, bottom) = if y < t {
            (y as i64, 0, t)
        } else {
            (y as i64 - grid.y as i64, t, vh)
        };
        [
            px as i32,
            py as i32 + offset as i32,
            w as i32,
            h as i32,
            left as i32,
            top as i32,
            right as i32,
            bottom as i32,
        ]
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl Grid {
    /// 行列号均从零开始，包含表头。配置检查成功后才替换当前布局。
    pub fn set_layout(&mut self, json: &str, scale: f64) -> Result<(), String> {
        let mut o: Options = serde_json::from_str(json).map_err(|e| format!("布局配置无效 {e}"))?;
        if !(0.1..=16.).contains(&scale) {
            return Err("缩放比例无效".into());
        }
        let px = |v: Option<f64>, d: f64| (v.unwrap_or(d).clamp(0., 128.) * scale).round() as u32;
        let mut arrows = std::mem::take(&mut o.arrow_alpha);
        for (alpha, mask) in arrows.iter_mut().zip(o.arrow_masks) {
            if !alpha.is_empty() && alpha.len() != 32 * 32 {
                return Err("箭头透明度图必须为 32×32 像素".into());
            }
            // 旧版按位遮罩仍可用，加载时统一展开为新的透明度格式。
            if alpha.is_empty() && mask.iter().any(|&v| v != 0) {
                for y in 0..32 {
                    for x in 0..32 {
                        let i = (y / 2) * 16 + x / 2;
                        alpha.push(if mask[i / 32] & (1 << (i % 32)) != 0 {
                            255
                        } else {
                            0
                        });
                    }
                }
            }
            if alpha.iter().all(|&v| v == 0) {
                alpha.clear()
            }
        }
        let skin = Skin {
            alignment: alignment::Alignment::build(self, &mut o)?,
            star: rgb(o.star_color.clone(), [220, 38, 38])?,
            line: rgb(o.border_color.clone(), [222, 229, 239])?,
            focus: rgb(o.focus_color.clone(), [37, 99, 235])?,
            stroke: if o.border == Some(false) {
                0
            } else {
                px(o.border_width, 1.)
            },
            outer: [px(o.cell_gap, 0.), px(o.cell_radius, 0.)],
            gap: px(o.gap, 3.) + px(o.cell_gap, 0.),
            radius: px(o.radius, 4.),
            padding: px(o.padding, 9.),
            unit: px(None, 1.).max(1),
            arrows,
        };
        let geometry = if !o.expand_rows.is_empty()
            || !o.subtables.is_empty()
            || o.sticky_header
            || !o.header_groups.is_empty()
            || !o.header_heights.is_empty()
            || !o.fixed_left.is_empty()
            || !o.fixed_right.is_empty()
            || !o.column_widths.is_empty()
            || !o.row_heights.is_empty()
            || !o.merges.is_empty()
        {
            Some(Geometry::new(self, o, scale)?)
        } else {
            None
        };
        self.revision = self.revision.wrapping_add(1);
        self.geometry = geometry;
        self.skin = skin;
        self.scroll_to(self.x, self.y, self.viewport[0], self.viewport[1]);
        Ok(())
    }
    pub fn extent(&self) -> Vec<u32> {
        if let Some(g) = &self.geometry {
            vec![g.x.total(), g.y.total()]
        } else {
            vec![self.width * self.cols, self.height * self.rows]
        }
    }
    pub fn origin(&self) -> Vec<f64> {
        vec![self.x as f64, self.y as f64]
    }
    pub fn root_cell(&self, row: u32, col: u32) -> Vec<u32> {
        if let Some(g) = &self.geometry {
            let s = g.span(self, row, col);
            return vec![s.row, s.col];
        }
        vec![row, col]
    }
    /// 固定合计条只遍历可见的原始行或列，合并区域不应吞掉相邻字段的累计值。
    /// 每项依次为逻辑下标、起点、长度、可见区间的左右（或上下）端点。
    pub fn summary_boxes(&self, vertical: bool) -> Vec<i32> {
        let mut out = vec![];
        let limit = self.viewport[if vertical { 1 } else { 0 }];
        let Some(g) = &self.geometry else {
            let (step, offset, count) = if vertical {
                (self.height, self.y, self.rows)
            } else {
                (self.width, self.x, self.cols)
            };
            for i in offset / step..count {
                let start = (i * step) as i64 - offset as i64;
                if start >= limit as i64 {
                    break;
                }
                out.extend([i as i32, start as i32, step as i32, 0, limit as i32]);
            }
            return out;
        };
        let [left, right, top] = g.pins(self);
        let mut p = if vertical { 0 } else { g.x.start };
        while p < limit {
            let (axis, offset, pin, tail) = if vertical {
                (&g.y, self.y, top, 0)
            } else {
                (&g.x, self.x, left, right)
            };
            let (pos, clip, end) = if p < pin {
                (p, 0, pin)
            } else if p >= limit - tail {
                (
                    axis.total() - tail + p - (limit - tail),
                    limit - tail,
                    limit,
                )
            } else {
                (p.saturating_add(offset), pin, limit - tail)
            };
            if pos >= axis.total() {
                break;
            }
            let i = axis.find(pos);
            let start = axis.at(i);
            let length = axis.at(i + 1) - start;
            let size = if vertical {
                length - g.children.extra(i)
            } else {
                length
            };
            let logical = if vertical { i } else { g.logical(i) };
            out.extend([
                logical as i32,
                p as i32 - (pos - start) as i32,
                size as i32,
                clip as i32,
                end as i32,
            ]);
            p = p.saturating_add(length - (pos - start)).min(end);
        }
        out
    }

    /// 查询某列在指定层所属的分组矩形，坐标与 cell_box 一致。无分组时返回空数组。
    pub fn header_box(&self, level: u32, col: u32) -> Vec<i32> {
        self.geometry
            .as_ref()
            .and_then(|g| g.header_box(self, level as usize, col))
            .map(|b| b.to_vec())
            .unwrap_or_default()
    }
    /// 返回完整矩形及所在吸附分区的裁剪边界，供输入法宿主和浮层共享。
    pub fn cell_box(&self, row: u32, col: u32) -> Vec<i32> {
        if row >= self.rows || col >= self.cols {
            return vec![0; 8];
        }
        if let Some(g) = &self.geometry {
            return g.rect(self, row, col).to_vec();
        }
        vec![
            (col * self.width) as i32 - self.x as i32,
            (row * self.height) as i32 - self.y as i32,
            self.width as i32,
            self.height as i32,
            0,
            0,
            self.viewport[0] as i32,
            self.viewport[1] as i32,
        ]
    }
    /// Tab 按视觉列顺序移动，抵达行尾时换行。避免把合并区域的内部坐标当作新的落点。
    pub fn tab_target(&self, backwards: bool) -> Vec<u32> {
        let (r, c) = self.focus;
        let mut row = r;
        let mut visual = self.geometry.as_ref().map_or(c, |g| g.visual(c));
        loop {
            if backwards {
                if visual == 0 {
                    if row <= 1 {
                        break;
                    }
                    row -= 1;
                    visual = self.cols - 1;
                } else {
                    visual -= 1
                }
            } else if visual + 1 == self.cols {
                if row + 1 >= self.rows {
                    break;
                }
                row += 1;
                visual = 0;
            } else {
                visual += 1
            }
            let col = self.geometry.as_ref().map_or(visual, |g| g.logical(visual));
            if self.root_cell(row, col) == [row, col] && !self.is_taken_over(row, col) {
                return vec![row, col];
            }
        }
        vec![r, c]
    }

    /// 跨过已合并的范围，方向键按固定列重排后的视觉顺序移动。
    pub fn neighbor(&self, r: u32, c: u32, dr: i32, dc: i32) -> Vec<u32> {
        let Some(g) = &self.geometry else {
            return vec![
                r.saturating_add_signed(dr).min(self.rows - 1),
                c.saturating_add_signed(dc).min(self.cols - 1),
            ];
        };
        if r >= self.rows || c >= self.cols {
            return vec![];
        }
        let s = g.span(self, r, c);
        let row = if dr > 0 { s.row + s.rows - 1 } else { s.row };
        let i = g.visual(s.col) + if dc > 0 { s.cols - 1 } else { 0 };
        self.root_cell(
            row.saturating_add_signed(dr).min(self.rows - 1),
            g.logical(i.saturating_add_signed(dc).min(self.cols - 1)),
        )
    }
    /// 分区起点由缓存队列给定，不能按当前分区高度再次回退到最后一屏。
    pub fn paint_origin(&mut self, x: u32, y: u32, width: u32, height: u32) {
        self.x = x;
        self.y = y;
        self.viewport = [width, height];
    }
    pub fn editor_metrics(&self) -> Vec<u32> {
        vec![
            self.skin.gap,
            self.skin.radius,
            self.skin.padding,
            self.skin.stroke,
        ]
    }
}
impl Grid {
    pub(super) fn visit_boxes<E>(
        &self,
        mut visit: impl FnMut(u32, u32, [i32; 8]) -> Result<(), E>,
    ) -> Result<(), E> {
        let g = self.geometry.as_ref().unwrap();
        let [vw, vh] = self.viewport;
        let [_, right, top] = g.pins(self);
        let mut y = 0;
        let mut seen = std::collections::BTreeSet::new();
        while y < vh {
            if y >= top && y.saturating_add(self.y) >= g.y.total() {
                break;
            }
            let (row, _) = g.raw_hit(self, 0, y);
            let mut x = g.x.start;
            while x < vw {
                if x < vw - right && self.x.saturating_add(x) >= g.x.total() - right {
                    x = vw - right;
                    continue;
                }
                let (_, col) = g.raw_hit(self, x, y);
                let s = g.span(self, row, col);
                let b = g.rect(self, row, col);
                if seen.insert((s.row, s.col)) {
                    visit(s.row, s.col, b)?
                }
                let next = (b[0] + b[2]).min(b[6]).max(0) as u32;
                if next <= x {
                    break;
                }
                x = next;
            }
            y = if y < top {
                top
            } else {
                g.y.at(row + 1).saturating_sub(self.y)
            };
        }
        Ok(())
    }
}
