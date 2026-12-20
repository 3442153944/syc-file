//! 行下子表占用独立的纵向空间，格内子表只替换目标格。两者均不向父表插入数据行。
//! 绘制和点击使用同一个分格函数，固定列、滚动裁剪及非整数缩放下均按物理像素定位。
use super::super::target::Target;
use super::{Geometry, Grid, Options};
use serde::Deserialize;
use std::collections::BTreeMap;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Spec {
    row: u32,
    col: Option<u32>,
    weights: Vec<u32>,
    data: Vec<Vec<String>>,
    row_height: Option<f64>,
    render: Option<serde_json::Value>,
}
struct Child {
    index: u32,
    grid: Grid,
    edges: Vec<u32>,
    data: Vec<Vec<String>>,
}
#[derive(Default)]
pub(in crate::yl_table_core::interaction) struct Children {
    tables: BTreeMap<(u32, Option<u32>), Child>,
}
impl Children {
    pub(super) fn build(grid: &Grid, o: &mut Options, scale: f64) -> Result<Self, String> {
        let mut children = Self::default();
        if o.subtables.len() > 4096 {
            return Err("同时挂载的子表超过 4096 张".into());
        }
        for (index, s) in o.subtables.drain(..).enumerate() {
            let cols = s.weights.len();
            if s.row == 0
                || s.row >= grid.rows
                || s.col.is_some_and(|c| c >= grid.cols)
                || cols == 0
                || s.data.is_empty()
                || s.data.iter().any(|r| r.len() != cols)
                || children.tables.contains_key(&(s.row, s.col))
            {
                return Err("子表位置重复、越界或各行列数不一致".into());
            }
            for rule in &o.merges {
                let p = rule.range;
                let in_row = s.row >= p.row && s.row < p.row.saturating_add(p.rows);
                if in_row
                    && match s.col {
                        None => s.row + 1 < p.row.saturating_add(p.rows),
                        Some(c) => c >= p.col && c < p.col.saturating_add(p.cols),
                    }
                {
                    return Err("子表不能切开合并区域或占用被合并的单元格".into());
                }
            }
            let mut edges = vec![0u32];
            for weight in s.weights {
                if weight == 0 {
                    return Err("子表列宽权重必须大于零".into());
                }
                edges.push(
                    edges
                        .last()
                        .unwrap()
                        .checked_add(weight)
                        .ok_or("子表权重超出范围")?,
                );
            }
            let height = (s.row_height.unwrap_or(32.) * scale).round() as u32;
            if !(12..=16384).contains(&height) || s.data.len() > 16384 / height as usize {
                return Err("子表高度超出范围".into());
            }
            let mut child = Grid::new(s.data.len() as u32, cols as u32, 1, height)?;
            child.child_weights = Some(edges.clone());
            child.focus = (u32::MAX, u32::MAX);
            child.anchor = child.focus;
            if let Some(plan) = s.render {
                child.set_render(&plan.to_string(), true)?
            }
            if s.col.is_some() {
                let h = o
                    .row_heights
                    .entry(s.row)
                    .or_insert(grid.height as f64 / scale);
                *h = h.max(child.rows as f64 * height as f64 / scale);
            }
            children.tables.insert(
                (s.row, s.col),
                Child {
                    index: index as u32,
                    grid: child,
                    data: s.data,
                    edges,
                },
            );
        }
        // 先确定同一行所有内嵌表所需的最小高度，再累加下挂表，配置顺序不影响结果。
        for (&(r, c), child) in &children.tables {
            if c.is_none() {
                *o.row_heights.entry(r).or_insert(grid.height as f64 / scale) +=
                    (child.grid.rows * child.grid.height) as f64 / scale
            }
        }
        Ok(children)
    }
    pub(super) fn extra(&self, row: u32) -> u32 {
        self.tables
            .get(&(row, None))
            .map_or(0, |v| v.grid.height * v.grid.rows)
    }
    pub(in crate::yl_table_core::interaction) fn inline(&self, row: u32, col: u32) -> bool {
        self.tables.contains_key(&(row, Some(col)))
    }
}
impl Child {
    fn x(&self, col: u32, w: i32) -> i32 {
        (self.edges[col as usize] as u64 * w as u64 / *self.edges.last().unwrap() as u64) as i32
    }
    fn y(&self, row: u32, h: i32) -> i32 {
        (row as i64 * h as i64 / self.grid.rows as i64) as i32
    }
    fn visit(&self, b: [i32; 8], mut f: impl FnMut(u32, u32, [i32; 8])) {
        let [x, y, w, h, l, t, right, bottom] = b;
        if x >= right || y >= bottom || x + w <= l || y + h <= t {
            return;
        }
        // 从裁剪窗口附近开始，避免滚动到长明细末尾时逐行跳过前缀。
        let first = ((t - y).max(0) as i64 * self.grid.rows as i64 / h.max(1) as i64) as u32;
        for r in first..self.grid.rows {
            let top = y + self.y(r, h);
            let end = y + self.y(r + 1, h);
            if top >= bottom {
                break;
            }
            if end <= t {
                continue;
            }
            for c in 0..self.grid.cols {
                let left = x + self.x(c, w);
                let next = x + self.x(c + 1, w);
                if left >= right {
                    break;
                }
                if next <= l || next == left {
                    continue;
                }
                f(
                    r,
                    c,
                    [left, top, next - left, end - top, l, t, right, bottom],
                );
            }
        }
    }
}
impl Geometry {
    fn child_box(&self, parent: &Grid, r: u32, c: Option<u32>) -> [i32; 8] {
        if let Some(col) = c {
            return self.rect(parent, r, col);
        }
        let [vw, vh] = parent.viewport;
        let h = self.children.extra(r);
        let y = (self.y.at(r + 1) - h) as i64 - parent.y as i64;
        [
            0,
            y as i32,
            vw as i32,
            h as i32,
            0,
            self.pins(parent)[2] as i32,
            vw as i32,
            vh as i32,
        ]
    }
    pub(in crate::yl_table_core::interaction) fn paint_children(
        &self,
        parent: &Grid,
        renderer: &mut Target,
    ) {
        if self.x.start > 0 {
            let w = self.x.start as i32;
            let [_, _, pin] = self.pins(parent);
            let vh = parent.viewport[1];
            // 表头占位与数据行共用左侧固定栏，展开内容跨过该栏铺满视口。
            let mut y = 0;
            while y < vh {
                let sticky = y < pin;
                let pos = if sticky {
                    0
                } else {
                    parent.y.saturating_add(y)
                };
                if pos >= self.y.total() {
                    break;
                }
                let row = self.y.find(pos);
                let top = self.y.at(row);
                let end = self.y.at(row + 1);
                let h = end - top - self.children.extra(row);
                let py = top as i64 - if sticky { 0 } else { parent.y as i64 };
                let background = if row == 0 {
                    [239, 243, 249]
                } else if row % 2 == 1 {
                    [255; 3]
                } else {
                    [247, 249, 252]
                };
                let mut decoration = crate::yl_table_core::interaction::Decoration::default();
                decoration.expansion = self.expand_rows.get(&row).copied();
                if row != 0 && row == self.hover_expansion {
                    decoration.tag = [45, 140, 240, 255];
                }
                renderer.set_box(
                    u32::MAX - 6000,
                    row,
                    crate::yl_table_core::Cell {
                        text: String::new(),
                        background,
                    },
                    false,
                    0,
                    None,
                    [
                        0,
                        py as i32,
                        w,
                        h as i32,
                        0,
                        if sticky { 0 } else { pin as i32 },
                        w,
                        vh as i32,
                    ],
                    false,
                    [0, 1, 0],
                    decoration,
                );
                y = if sticky { pin } else { end - parent.y };
            }
        }
        if self.children.tables.is_empty() {
            return;
        }
        let first = self.y.find(parent.y);
        let last = self.y.find(parent.y.saturating_add(parent.viewport[1]));
        for (&(row, col), child) in self
            .children
            .tables
            .range((first, None)..=(last, Some(u32::MAX)))
        {
            let b = self.child_box(parent, row, col);
            child.visit(b, |r, c, bounds| {
                // 预留高位绘制槽，与分组表头和父表数据坐标隔离。
                child.grid.paint_one(
                    renderer,
                    u32::MAX - 8192 - child.index,
                    r * child.grid.cols + c,
                    r,
                    c,
                    child.data[r as usize][c as usize].clone(),
                    false,
                    bounds,
                    &|_, _, _| None,
                );
            });
        }
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl Grid {
    /// 子表实例在独立表面绘制时仍沿用父表的裁剪分区和物理坐标。
    pub fn subtable_box(&self, row: u32, col: Option<u32>) -> Vec<i32> {
        let Some(g) = &self.geometry else {
            return vec![];
        };
        if !g.children.tables.contains_key(&(row, col)) {
            return vec![];
        }
        g.child_box(self, row, col).to_vec()
    }
    /// 鼠标跨行时才更新悬停状态，传入零取消悬停。展开栏不改变父表焦点。
    pub fn hover_expansion(&mut self, row: u32) {
        if let Some(g) = &mut self.geometry {
            g.hover_expansion = if g.expand_rows.contains_key(&row) {
                row
            } else {
                0
            };
        }
    }

    /// 固定展开栏单独处理点击，避免触发第一列的编辑、选择和排序。
    /// 返回空数组表示栏外，栏内返回行号和是否有可操作的箭头。
    pub fn expansion_hit(&self, x: u32, y: u32) -> Vec<u32> {
        let Some(g) = &self.geometry else {
            return vec![];
        };
        if x >= g.x.start || y >= self.viewport[1] {
            return vec![];
        }
        let pos = if y < g.pins(self)[2] {
            y
        } else {
            self.y.saturating_add(y)
        };
        if pos >= g.y.total() {
            return vec![0, 0];
        }
        let r = g.y.find(pos);
        if pos >= g.y.at(r + 1) - g.children.extra(r) {
            return vec![];
        }
        vec![r, g.expand_rows.contains_key(&r) as u32]
    }

    /// 命中返回子表配置下标、子表行号和列号。无命中时返回空数组。
    pub fn subtable_hit(&self, x: u32, y: u32) -> Vec<u32> {
        let Some(g) = &self.geometry else {
            return vec![];
        };
        if g.children.tables.is_empty() || x >= self.viewport[0] || y >= self.viewport[1] {
            return vec![];
        }
        let (row, col) = g.raw_hit(self, x, y);
        for pos in [Some(col), None] {
            if let Some(child) = g.children.tables.get(&(row, pos)) {
                let mut hit = vec![];
                child.visit(
                    g.child_box(self, row, pos),
                    |r, c, [left, top, w, h, l, t, right, bottom]| {
                        if (left.max(l)..(left + w).min(right)).contains(&(x as i32))
                            && (top.max(t)..(top + h).min(bottom)).contains(&(y as i32))
                        {
                            hit = vec![child.index, r, c]
                        }
                    },
                );
                if !hit.is_empty() {
                    return hit;
                }
            }
        }
        vec![]
    }
}
