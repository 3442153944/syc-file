//! 按逻辑行列解析对齐，滚动槽位和固定列的显示顺序不会影响配置。
//! 两个方向分别继承，单元格只指定垂直位置时仍保留列的水平设置。
use super::{Grid, Options};
use serde::Deserialize;
use std::collections::BTreeMap;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Horizontal {
    Left,
    Center,
    Right,
}
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Vertical {
    Top,
    #[serde(alias = "center")]
    Middle,
    Bottom,
}
#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Style {
    wrap: Option<bool>,
    align: Option<Horizontal>,
    vertical_align: Option<Vertical>,
}
#[derive(Deserialize)]
pub(super) struct Override {
    row: u32,
    col: u32,
    #[serde(flatten)]
    style: Style,
}
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Alignment {
    base: Style,
    columns: BTreeMap<u32, Style>,
    cells: BTreeMap<(u32, u32), Style>,
}
impl Alignment {
    pub(super) fn build(grid: &Grid, o: &mut Options) -> Result<Self, String> {
        if o.column_alignments.keys().any(|&c| c >= grid.cols) {
            return Err("对齐配置列号越界".into());
        }
        let mut cells = BTreeMap::new();
        for entry in o.cell_alignments.drain(..) {
            if entry.row >= grid.rows || entry.col >= grid.cols {
                return Err("对齐配置单元格越界".into());
            }
            cells.insert((entry.row, entry.col), entry.style);
        }
        Ok(Self {
            base: Style {
                wrap: o.wrap,
                align: o.align,
                vertical_align: o.vertical_align,
            },
            columns: std::mem::take(&mut o.column_alignments),
            cells,
        })
    }
}
impl Grid {
    pub(in crate::yl_table_core::interaction) fn alignment(
        &self,
        r: u32,
        c: u32,
        kind: u8,
    ) -> [u8; 3] {
        let a = &self.skin.alignment;
        let cell = a.cells.get(&(r, c)).copied().unwrap_or_default();
        let col = a.columns.get(&c).copied().unwrap_or_default();
        let default = if matches!(kind & 127, 2 | 3 | 8..=127) {
            Horizontal::Center
        } else {
            Horizontal::Left
        };
        [
            cell.align.or(col.align).or(a.base.align).unwrap_or(default) as u8,
            cell.vertical_align
                .or(col.vertical_align)
                .or(a.base.vertical_align)
                .unwrap_or(Vertical::Middle) as u8,
            cell.wrap
                .or_else(|| self.cell_wraps.get(&(r, c)).copied())
                .or(col.wrap)
                .or(a.base.wrap)
                .unwrap_or(false) as u8,
        ]
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl Grid {
    /// 回调返回空值时移除动态覆盖。手动设置的单元格样式优先于回调。
    pub fn set_cell_wrap(&mut self, row: u32, col: u32, value: Option<bool>) {
        if row >= self.rows || col >= self.cols {
            return;
        }
        if let Some(wrap) = value {
            self.cell_wraps.insert((row, col), wrap);
        } else {
            self.cell_wraps.remove(&(row, col));
        }
    }
    /// 只收集视口内的逻辑格，合并区域仅发送根节点，避免为整张虚拟表调用宿主函数。
    pub fn wrap_targets(&self) -> Vec<u32> {
        let mut result = Vec::new();
        if self.geometry.is_some() {
            let _ = self.visit_boxes(|r, c, _| {
                result.extend([r, c]);
                Ok::<(), ()>(())
            });
        } else {
            let rows = self
                .y
                .saturating_add(self.viewport[1])
                .div_ceil(self.height)
                .min(self.rows);
            let cols = self
                .x
                .saturating_add(self.viewport[0])
                .div_ceil(self.width)
                .min(self.cols);
            for r in self.y / self.height..rows {
                for c in self.x / self.width..cols {
                    result.extend([r, c])
                }
            }
        }
        result
    }
    /// 换行与对齐分别继承，同一列可以只覆盖个别单元格。
    pub fn cell_wrap(&self, row: u32, col: u32) -> bool {
        if row >= self.rows || col >= self.cols {
            return false;
        }
        let root = self.root_cell(row, col);
        self.alignment(root[0], root[1], 0)[2] != 0
    }
    /// 左、中、右与上、中、下分别用 0、1、2 表示。合并区域使用左上角的配置。
    pub fn cell_alignment(&self, row: u32, col: u32) -> Vec<u8> {
        if row >= self.rows || col >= self.cols {
            return vec![];
        }
        let root = self.root_cell(row, col);
        self.alignment(root[0], root[1], self.control_kind(root[0], root[1]))[..2].to_vec()
    }
}
