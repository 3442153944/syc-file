//! 像素流宿主用已发布帧命中，不依赖工作线程当前绘制的表格。
use super::{Grid, PixelInput};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Sizes {
    pub columns: BTreeMap<usize, u32>,
    pub rows: BTreeMap<u32, u32>,
    pub drag: Option<Drag>,
}

impl Sizes {
    pub fn reset_rows(&mut self) {
        self.rows.clear();
        self.drag = None;
    }
}

pub struct Drag {
    pub axis: i32,
    index: i32,
    start: i32,
    size: i32,
    direction: i32,
    scale: f32,
    max_size: u32,
}

pub struct Layout {
    input: PixelInput,
    grid: Grid,
}

impl Sizes {
    pub fn resize(&mut self, x: i32, y: i32) -> bool {
        let Some(d) = &self.drag else { return false };
        let column = d.axis == 1;
        let delta = (if column { x } else { y }).saturating_sub(d.start);
        let size = d.size.saturating_add(d.direction.saturating_mul(delta));
        let value = ((size as f32 / d.scale).round() as u32).clamp(36, d.max_size);
        let previous = if column {
            self.columns.insert(d.index as usize, value)
        } else {
            self.rows.insert(d.index as u32, value)
        };
        previous != Some(value)
    }
}

impl Layout {
    pub fn update(cache: &mut Option<Self>, mut input: PixelInput) -> Result<(), String> {
        input.icons = Default::default();
        let (x, y) = (input.x, input.y);
        if cache.as_ref().is_none_or(|old| !old.input.same_layout(&input)) {
            let grid = input.grid((42. * input.scale).round() as u32)?;
            *cache = Some(Layout { input, grid });
        }
        if let Some(Layout { input, grid }) = cache {
            grid.scroll_to(x, y, input.width, input.height);
        }
        Ok(())
    }

    pub fn visible_rows(&self) -> (i32, i32, Vec<i32>) {
        let Layout { grid, input } = self;
        let header = grid.cell_box(0, 0)[3];
        // 仅向固定操作列提供可见的边界，首行可能被吸顶表头部分遮住。
        if input.count == 0 || header >= input.height as i32 { return (header, 0, Vec::new()); }
        let first = grid.hit(0, header as u32)[0].max(1);
        let mut edges = Vec::new();
        for i in first..=input.count {
            let cell = grid.cell_box(i, 0);
            if edges.is_empty() { edges.push(cell[1] - header); }
            let bottom = cell[1] + cell[3];
            edges.push(bottom - header);
            if bottom >= input.height as i32 { break; }
        }
        (header, first as i32 - 1, edges)
    }

    /// 只认当前帧的省略标记和单元格可见范围，排除尾行下方空白与吸顶区遮挡。
    pub fn overflow_hit(&self, pairs: &[u32], x: i32, y: i32) -> Option<(usize, usize)> {
        if pairs.is_empty() || x < 0 || y < 0
            || x as u32 >= self.input.width || y as u32 >= self.input.height {
            return None;
        }
        let hit = self.grid.hit(x as u32, y as u32);
        let (row, col) = (hit[0], hit[1]);
        if !pairs.chunks_exact(2).any(|pair| pair == [row, col]) { return None; }
        let b = self.grid.cell_box(row, col);
        let inside = x >= b[0].max(b[4]) && y >= b[1].max(b[5])
            && x < (b[0] + b[2]).min(b[6]) && y < (b[1] + b[3]).min(b[7]);
        inside.then_some((row as usize, col as usize))
    }

    pub fn hit_row(&self, y: i32) -> i32 {
        if y < 0 || y >= self.input.height as i32 { return -1; }
        let row = self.grid.hit(0, y as u32)[0];
        let cell = self.grid.cell_box(row, 0);
        if row == 0 || y >= cell[1] + cell[3] { -1 } else { row as i32 - 1 }
    }

    pub fn jump(&self, target: i32, top: f32) -> f32 {
        let Layout { grid, input } = self;
        if target < 0 || target as u32 >= input.count { return top; }
        let cell = grid.cell_box(target as u32 + 1, 0);
        let header = grid.cell_box(0, 0)[3];
        let shift = if cell[1] < header { cell[1] - header }
            else { (cell[1] + cell[3] - input.height as i32).max(0) };
        (top + shift as f32).max(0.)
    }

    pub fn target(&self, x: i32, y: i32) -> Option<Drag> {
        let Layout { grid, input } = self;
        let hit = grid.resize_target(x as u32, y as u32, (3. * input.scale).round() as u32);
        let &[axis, index, size, direction] = hit.as_slice() else { return None };
        // 固定表头不能拖出视口，否则用户无法再次命中它的下边界。
        let max_size = if axis == 3 {
            ((input.height as f32 / input.scale).floor() as u32).saturating_sub(36).clamp(36, 16384)
        } else {
            16384
        };
        Some(Drag {
            axis, index, size, direction, scale: input.scale, max_size,
            start: if axis == 1 { x } else { y },
        })
    }
}
