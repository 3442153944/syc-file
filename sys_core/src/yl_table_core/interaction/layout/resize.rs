//! 命中时锁定单个数据列、数据行或表头层。返回实际尺寸和拖动方向，
//! 移动过程中即使边界经过其他单元格也不重新选取目标。
use super::Grid;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl Grid {
    /// 返回 [类型, 下标, 当前设备像素, 方向]。类型 1 为列、2 为行、3 为表头层。
    pub fn resize_target(&self, x: u32, y: u32, margin: u32) -> Vec<i32> {
        if x >= self.viewport[0] || y >= self.viewport[1] {
            return vec![];
        }
        let m = margin.clamp(1, 10) as i32;
        let before = |p: u32| p.saturating_sub(m as u32 + 1);
        let Some(g) = self.geometry.as_ref() else {
            let px = self.x + x;
            let py = self.y + y;
            if px > self.cols * self.width || py > self.rows * self.height {
                return vec![];
            }
            let col = (px + m as u32) / self.width;
            if py < self.height
                && col > 0
                && col <= self.cols
                && px.abs_diff(col * self.width) <= m as u32
            {
                return vec![1, col as i32 - 1, self.width as i32, 1];
            }
            let row = (py + m as u32) / self.height;
            if row > 0 && row <= self.rows && py.abs_diff(row * self.height) <= m as u32 {
                return vec![
                    if row == 1 { 3 } else { 2 },
                    row as i32 - 1,
                    self.height as i32,
                    1,
                ];
            }
            return vec![];
        };
        let (row, col) = g.raw_hit(self, x, y);
        let [left, right, top] = g.pins(self);
        if row == 0 {
            // 右侧固定列以右边为锚点，向左拖动左边界增加列宽。
            for sample in [
                x.saturating_add(m as u32).min(self.viewport[0] - 1),
                before(x),
            ] {
                let (_, c) = g.raw_hit(self, sample, y);
                let (first, last) = g.column_edge(self, c, y as i32);
                let i = g.visual(first);
                let j = g.visual(last);
                let pin_right = right > 0 && g.x.at(i) >= g.x.total() - right;
                let (col, k, edge, dir) = if pin_right {
                    (
                        first,
                        i,
                        self.viewport[0] as i64 + g.x.at(i) as i64 - g.x.total() as i64,
                        -1,
                    )
                } else {
                    let end = g.x.at(j + 1);
                    let pos = if end <= left {
                        end as i64
                    } else {
                        end as i64 - self.x as i64
                    };
                    if end > left && (pos <= left as i64 || pos > (self.viewport[0] - right) as i64)
                    {
                        continue;
                    }
                    (last, j, pos, 1)
                };
                if (edge - x as i64).abs() <= m as i64 {
                    return vec![1, col as i32, (g.x.at(k + 1) - g.x.at(k)) as i32, dir];
                }
            }
        }
        if let Some((level, h)) = g.level_edge(self, col, y as i32, m) {
            return vec![3, level as i32, h as i32, 1];
        }
        let (r, c) = g.raw_hit(self, x, before(y));
        if r > 0 {
            let s = g.span(self, r, c);
            let last = s.row + s.rows - 1;
            let end = g.y.at(last + 1) - g.children.extra(last);
            let edge = end as i64 - self.y as i64;
            if edge > top as i64 && (y as i64 - edge).abs() <= m as i64 {
                return vec![2, last as i32, (end - g.y.at(last)) as i32, 1];
            }
        }
        vec![]
    }
}
