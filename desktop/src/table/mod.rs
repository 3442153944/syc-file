//! Slint 软件后端仅创建可见行列控件，滚动、裁剪与命中坐标由 yl_table_core 计算。
//! GPU 宿主可把同一份 Grid 交给 paint_gpu，不经 CPU 回读整帧。
//! 软件路径不等价于原生 WGPU 渲染，不能据此推断 GPU 性能。
use crate::{AppWindow, TableBand, TableBridge, TableSlice};
use slint::{ComponentHandle, Model, ModelRc, SharedString};
use sys_core::yl_table_core::{Grid, TableRenderer};

const ROW_HEIGHT: u32 = 42;
const DEFAULT_WIDTH: u32 = 144;

type Row = ModelRc<SharedString>;

/// 移动业务快照，只在 Slint 访问可见行时构造对应的行模型。
pub fn rows(data: Vec<Vec<String>>) -> ModelRc<Row> {
    type Data = std::rc::Rc<Vec<Vec<String>>>;
    struct Snapshot(Data);

    // 行模型引用快照中的一行，横向滚动时仅按需创建可见单元格字符串。
    struct Cells(Data, usize);
    impl Model for Cells {
        type Data = SharedString;
        fn row_count(&self) -> usize {
            self.0[self.1].len()
        }
        fn row_data(&self, index: usize) -> Option<SharedString> {
            self.0[self.1]
                .get(index)
                .map(|s| SharedString::from(s.as_str()))
        }
        fn model_tracker(&self) -> &dyn slint::ModelTracker {
            &()
        }
    }
    impl Model for Snapshot {
        type Data = Row;
        fn row_count(&self) -> usize {
            self.0.len()
        }
        fn row_data(&self, index: usize) -> Option<Row> {
            self.0.get(index)?;
            Some(ModelRc::new(Cells(self.0.clone(), index)))
        }
        fn model_tracker(&self) -> &dyn slint::ModelTracker {
            &()
        }
    }
    ModelRc::new(Snapshot(std::rc::Rc::new(data)))
}

struct Layout {
    count: u32,
    widths: Vec<u32>,
    grid: Grid,
}

impl Layout {
    fn new(count: u32, widths: Vec<u32>) -> Option<Self> {
        let mut grid = Grid::new(
            count.checked_add(1)?,
            widths.len().try_into().ok()?,
            DEFAULT_WIDTH,
            ROW_HEIGHT,
        )
        .ok()?;
        let column_widths: std::collections::BTreeMap<_, _> = widths.iter().enumerate().collect();
        grid.set_layout(
            &serde_json::json!({
                "stickyHeader": true,
                "columnWidths": column_widths,
            })
            .to_string(),
            1.0,
        )
        .ok()?;
        Some(Self {
            count,
            widths,
            grid,
        })
    }

    fn visible(&mut self, w: u32, h: u32, x: u32, y: u32) -> TableSlice {
        self.grid.scroll_to(x, y, w, h);
        let size = self.grid.extent();
        let origin = self.grid.origin();
        let start = self.grid.hit(0, ROW_HEIGHT);
        let end = self.grid.hit(w - 1, h - 1);
        let mut columns = Vec::new();
        for col in start[1]..=end[1] {
            let rect = self.grid.cell_box(0, col);
            columns.push(TableBand {
                index: col as i32,
                offset: rect[0],
                size: rect[2],
            });
        }
        let mut rows = Vec::new();
        for row in start[0].max(1)..=end[0] {
            let rect = self.grid.cell_box(row, 0);
            rows.push(TableBand {
                index: row as i32 - 1,
                offset: rect[1],
                size: rect[3],
            });
        }
        TableSlice {
            cols: ModelRc::new(slint::VecModel::from(columns)),
            bands: ModelRc::new(slint::VecModel::from(rows)),
            max_x: size[0].saturating_sub(w) as f32,
            max_y: size[1].saturating_sub(h) as f32,
            left: origin[0] as f32,
            top: origin[1] as f32,
            row_height: ROW_HEIGHT as i32,
        }
    }
}

pub fn install(app: &AppWindow) {
    // 在同一表格连续滚动时复用轴索引。交替绘制不同页面时按各自参数重新定位。
    let cached = std::cell::RefCell::new(None::<Layout>);
    app.global::<TableBridge>()
        .on_window_slice(move |rows, cols, widths, w, h, x, y| {
            if cols <= 0 || cols > 16384 || rows < 0 || w < 1 || h <= ROW_HEIGHT as i32 {
                return TableSlice::default();
            }
            let mut remaining = w as u32;
            let widths: Vec<_> = (0..cols)
                .map(|c| {
                    let mut width = widths
                        .row_data(c as usize)
                        .unwrap_or(DEFAULT_WIDTH as i32)
                        .clamp(36, 16384) as u32;
                    if c == cols - 1 {
                        width = width.max(remaining.min(16384));
                    }
                    remaining = remaining.saturating_sub(width);
                    width
                })
                .collect();
            let mut cache = cached.borrow_mut();
            if !cache
                .as_ref()
                .is_some_and(|v| v.count == rows as u32 && v.widths == widths)
            {
                *cache = Layout::new(rows as u32, widths);
            }
            cache
                .as_mut()
                .map(|v| v.visible(w as u32, h as u32, x.max(0) as u32, y.max(0) as u32))
                .unwrap_or_default()
        });
}

/// 供具备共享纹理能力的宿主调用。传入已应用视口、滚动和选区的 Grid，
/// 第 0 行为表头，数据行索引从 0 开始。设备和呈现时机由 GPU 宿主管理。
#[allow(dead_code)]
pub fn paint_gpu(grid: &Grid, renderer: &mut TableRenderer, headers: &Row, data: &ModelRc<Row>) {
    let result = grid.paint(renderer, |r, c| {
        let cell = if r == 0 {
            headers.row_data(c as usize)
        } else {
            data.row_data((r - 1) as usize)
                .and_then(|row| row.row_data(c as usize))
        };
        Ok::<_, std::convert::Infallible>(cell.unwrap_or_default().to_string())
    });
    match result {
        Ok(()) => (),
        Err(never) => match never {},
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn million_rows_use_visible_bands_and_reach_the_tail() {
        let mut layout = Layout::new(1_000_000, vec![180, 100, 160]).unwrap();
        let frame = layout.visible(250, 420, 181, 18);
        assert_eq!(frame.cols.row_data(0).unwrap().index, 1);
        assert_eq!(frame.bands.row_data(0).unwrap().offset, 24);
        assert_eq!(frame.bands.row_count(), 10);
        let end = layout.visible(250, 420, u32::MAX, u32::MAX);
        assert_eq!(
            end.bands.row_data(end.bands.row_count() - 1).unwrap().index,
            999_999
        );
        assert_eq!(end.left, 190.);
    }

    #[test]
    fn empty_table_keeps_headers() {
        let mut layout = Layout::new(0, vec![100]).unwrap();
        let frame = layout.visible(100, 150, 0, 0);
        assert_eq!(frame.bands.row_count(), 0);
        assert_eq!(frame.cols.row_count(), 1);
    }
}
