//! 分组标题占用表头内部的独立层级。对表单和剪贴板仍只暴露一个逻辑表头行，
//! 这样变更表头深度时，校验、编辑和条件合并使用的数据行号不会改变。
use super::{Geometry, Grid, Options};
use serde::Deserialize;

#[derive(Deserialize)]
pub(super) struct Group {
    label: String,
    pub(super) col: u32,
    cols: u32,
    #[serde(default)]
    level: usize,
}
impl Group {
    fn end(&self) -> u32 {
        self.col + self.cols
    }
    fn contains(&self, col: u32) -> bool {
        (self.col..self.end()).contains(&col)
    }
}

pub(super) struct Headers {
    groups: Vec<Group>,
    // 每层的上边界，末项为整个表头的高度。
    offsets: Vec<u32>,
}
impl Headers {
    pub(super) fn new(grid: &Grid, o: &mut Options, scale: f64) -> Result<Self, String> {
        let mut groups = std::mem::take(&mut o.header_groups);
        groups.sort_by_key(|g| (g.level, g.col));
        let mut prev: Option<&Group> = None;
        for (i, g) in groups.iter().enumerate() {
            if g.cols == 0
                || g.cols > grid.cols.saturating_sub(g.col)
                || g.label.contains(['\n', '\r', '\t'])
            {
                return Err("表头分组范围或标题无效".into());
            }
            if prev.is_some_and(|p| p.level == g.level && p.end() > g.col) {
                return Err("同级表头分组不可重叠".into());
            }
            if g.level > 0
                && !groups[..i]
                    .iter()
                    .any(|p| p.level == g.level - 1 && p.contains(g.col) && g.end() <= p.end())
            {
                return Err("子表头必须完整落在上一级分组内".into());
            }
            prev = Some(g);
        }
        let levels = groups.last().map_or(1, |g| g.level + 2);
        if o.header_heights.keys().any(|&k| k as usize >= levels) {
            return Err("表头层级越界".into());
        }
        let base = o
            .row_heights
            .get(&0)
            .copied()
            .unwrap_or(grid.height as f64 / scale);
        let mut offsets = vec![0];
        for level in 0..levels {
            let h = (o
                .header_heights
                .get(&(level as u32))
                .copied()
                .unwrap_or(base)
                * scale)
                .round() as u32;
            if !(12..=16384).contains(&h) || offsets[level] + h > 16384 {
                return Err("表头高度超出范围".into());
            }
            offsets.push(offsets[level] + h);
        }
        if levels > 1 || !o.header_heights.is_empty() {
            o.row_heights.insert(0, offsets[levels] as f64 / scale);
        }
        Ok(Self { groups, offsets })
    }

    pub(super) fn check(&self, g: &Geometry) -> Result<(), String> {
        for group in &self.groups {
            if (group.col..group.end()).any(|c| {
                g.band(c) != g.band(group.col)
                    || g.visual(c) != g.visual(group.col) + (c - group.col)
            }) {
                return Err("表头分组不可跨越固定区域或不连续列".into());
            }
        }
        for rule in &g.rules {
            let s = rule.range;
            if s.row != 0 {
                continue;
            }
            if s.rows != 1 {
                return Err("表头与数据区域不可合并".into());
            }
            if self.groups.iter().any(|p| {
                p.col < s.col + s.cols
                    && s.col < p.end()
                    && !(p.contains(s.col) && s.col + s.cols <= p.end())
            }) {
                return Err("合并的表头必须属于同一分组".into());
            }
        }
        Ok(())
    }
    pub(super) fn leaf_top(&self, col: u32) -> u32 {
        self.groups
            .iter()
            .rev()
            .find(|g| g.contains(col))
            .map_or(0, |g| self.offsets[g.level + 1])
    }
}

impl Geometry {
    fn header_origin(&self, grid: &Grid) -> i32 {
        if self.pins(grid)[2] > 0 {
            0
        } else {
            -(grid.y as i32)
        }
    }
    pub(in crate::yl_table_core::interaction) fn header_hit(
        &self,
        grid: &Grid,
        col: u32,
        y: u32,
    ) -> u32 {
        let local = y as i64 - self.header_origin(grid) as i64;
        self.headers
            .groups
            .iter()
            .find(|p| p.contains(col) && local < self.headers.offsets[p.level + 1] as i64)
            .map_or(col, |p| p.col)
    }
    // 父级没有独立的宽度副本。任意子列变化后，各层标题都从相同的列边界计算跨度。
    fn group_box(&self, grid: &Grid, group: &Group) -> [i32; 8] {
        let mut b = self.rect(grid, 0, group.col);
        let i = self.visual(group.col);
        let offsets = &self.headers.offsets;
        b[1] = self.header_origin(grid) + offsets[group.level] as i32;
        b[2] = (self.x.at(i + group.cols) - self.x.at(i)) as i32;
        b[3] = (offsets[group.level + 1] - offsets[group.level]) as i32;
        b
    }
    pub(super) fn header_box(&self, grid: &Grid, level: usize, col: u32) -> Option<[i32; 8]> {
        self.headers
            .groups
            .iter()
            .find(|p| p.level == level && p.contains(col))
            .map(|p| self.group_box(grid, p))
    }
    pub(in crate::yl_table_core::interaction) fn paint_headers(
        &self,
        grid: &Grid,
        renderer: &mut super::super::target::Target,
    ) {
        let origin = self.header_origin(grid);
        if origin + self.y.at(1) as i32 <= 0 {
            return;
        }
        for group in &self.headers.groups {
            let b = self.group_box(grid, group);
            if b[0] + b[2] <= b[4] || b[0] >= b[6] || b[1] + b[3] <= b[5] || b[1] >= b[7] {
                continue;
            }
            // 分组只占用渲染槽位，不向 Grid 写入虚拟业务行。
            renderer.set_box(
                u32::MAX - group.level as u32,
                group.col,
                crate::yl_table_core::Cell {
                    text: group.label.clone(),
                    background: [239, 243, 249],
                },
                false,
                0,
                None,
                b,
                false,
                [1, 1, 0],
                Default::default(),
            );
        }
    }
    pub(super) fn level_edge(
        &self,
        grid: &Grid,
        col: u32,
        y: i32,
        tolerance: i32,
    ) -> Option<(u32, u32)> {
        let local = y - self.header_origin(grid);
        // 跨层的叶标题内部没有水平分隔线，不能在空白处命中其他分组的层高。
        let leaf = self.headers.leaf_top(col);
        self.headers
            .offsets
            .windows(2)
            .enumerate()
            .find_map(|(i, w)| {
                ((w[1] <= leaf || w[1] == self.y.at(1)) && (local - w[1] as i32).abs() <= tolerance)
                    .then_some((i as u32, w[1] - w[0]))
            })
    }
    pub(super) fn column_edge(&self, grid: &Grid, c: u32, y: i32) -> (u32, u32) {
        let local = y - self.header_origin(grid);
        for p in &self.headers.groups {
            if p.contains(c) && local < self.headers.offsets[p.level + 1] as i32 {
                return (p.col, p.end() - 1);
            }
        }
        let span = self.span(grid, 0, c);
        (span.col, span.col + span.cols - 1)
    }
}
