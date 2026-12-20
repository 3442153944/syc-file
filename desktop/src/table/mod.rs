//! Slint 保存业务模型和输入状态，图形设备及栅格化完全交给表格线程。
mod icons;
mod worker;
mod timing;
mod resize;

pub(crate) use icons::{ICON_EDGE, file_icons};

use crate::{AppWindow, TableBridge, TableFrame, TableRequest};
use slint::{ComponentHandle, Model, ModelExt, ModelRc, SharedString, VecModel};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use sys_core::yl_table_core::PixelInput;

type Row = ModelRc<SharedString>;
type Data = Arc<Vec<Vec<String>>>;
struct Snapshot {
    data: Data,
    slots: RefCell<Vec<Option<(usize, Row)>>>,
}

// 行模型引用快照中的一行，横向滚动时仅按需创建可见单元格字符串。
struct Cells(Data, usize, Vec<OnceCell<SharedString>>);
impl Model for Cells {
    type Data = SharedString;
    fn row_count(&self) -> usize {
        self.0[self.1].len()
    }
    fn row_data(&self, index: usize) -> Option<SharedString> {
        let text = self.0[self.1].get(index)?;
        Some(
            self.2[index]
                .get_or_init(|| SharedString::from(text.as_str()))
                .clone(),
        )
    }
    fn model_tracker(&self) -> &dyn slint::ModelTracker {
        &()
    }
}
impl Model for Snapshot {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    type Data = Row;
    fn row_count(&self) -> usize {
        self.data.len()
    }
    fn row_data(&self, index: usize) -> Option<Row> {
        let row = self.data.get(index)?;
        let mut slots = self.slots.borrow_mut();
        let position = index % slots.len();
        if let Some((id, cached)) = &slots[position] {
            if *id == index {
                return Some(cached.clone());
            }
        }
        let cells = ModelRc::new(Cells(
            self.data.clone(),
            index,
            vec![OnceCell::new(); row.len()],
        ));
        slots[position] = Some((index, cells.clone()));
        Some(cells)
    }
    fn model_tracker(&self) -> &dyn slint::ModelTracker {
        &()
    }
}

/// 移动业务快照，只在 Slint 访问可见行时构造对应的行模型。
pub fn rows(data: Vec<Vec<String>>) -> ModelRc<Row> {
    ModelRc::new(Snapshot {
        slots: RefCell::new(vec![None; data.len().min(128)]),
        data: Arc::new(data),
    })
}

// Slint 控件持有自己的输出槽，线程只传递编号，窗口关闭后不保留数据快照。
struct Surface {
    id: u64,
    frame: VecModel<TableFrame>,
    source: RefCell<Option<TableRequest>>,
    page_icons: RefCell<icons::Page>,
    generation: Cell<u64>,
    layout: RefCell<Option<resize::Layout>>,
    sizes: RefCell<resize::Sizes>,
    details: RefCell<Option<worker::Details>>,
}

thread_local! {
    static SURFACES: RefCell<HashMap<u64, Weak<Surface>>> = RefCell::new(HashMap::new());
}

impl Model for Surface {
    type Data = TableFrame;
    fn row_count(&self) -> usize {
        1
    }
    fn row_data(&self, index: usize) -> Option<TableFrame> {
        self.frame.row_data(index)
    }
    fn model_tracker(&self) -> &dyn slint::ModelTracker {
        self.frame.model_tracker()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl Surface {
    fn open() -> ModelRc<TableFrame> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let surface = Rc::new(Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            frame: VecModel::from(vec![TableFrame::default()]),
            source: RefCell::new(None),
            page_icons: RefCell::default(),
            generation: Cell::new(0),
            layout: RefCell::default(),
            sizes: RefCell::default(),
            details: RefCell::default(),
        });
        SURFACES.with_borrow_mut(|all| {
            all.retain(|_, w| w.strong_count() != 0);
            all.insert(surface.id, Rc::downgrade(&surface));
        });
        ModelRc::from(surface)
    }

    fn submit(&self, request: TableRequest, queue: &worker::Queue, force: bool) {
        let previous = self.source.replace(Some(request.clone()));
        if !force && previous.as_ref() == Some(&request) {
            return;
        }
        // 文件列表整批替换图标模型，滚轮、悬停和选中事件只共享这份不可变快照。
        if previous.as_ref().is_none_or(|prev| prev.icons != request.icons) {
            self.page_icons.replace(icons::Page::from_model(&request.icons));
        }
        // 同页进度更新沿用上一帧，直至新像素到达。换页或清空数据时才清除画面。
        let changed_page = previous.as_ref().is_none_or(|prev| prev.key != request.key
            || !prev.columns.iter().eq(request.columns.iter()));
        if previous.as_ref().is_none_or(|prev| !prev.columns.iter().eq(request.columns.iter())) {
            self.sizes.replace(Default::default());
        } else if changed_page || previous.as_ref().is_some_and(|prev| prev.rows.row_count() != request.rows.row_count()) {
            self.sizes.borrow_mut().reset_rows();
        }
        if changed_page || previous.as_ref().is_some_and(|prev| prev.rows != request.rows) {
            self.generation.set(self.generation.get().wrapping_add(1));
            // 只有本次传输的槽位在进度更新时保持稳定。管理列表重排后不可点击旧行。
            if changed_page || request.rows.row_count() == 0 || !request.key.as_str().starts_with("active:") {
                self.details.take();
                self.frame.set_row_data(0, TableFrame::default());
            }
        }
        if request.w < 1 || request.h < 1 || request.columns.row_count() == 0 {
            return;
        }
        let rows = match request.rows.as_any().downcast_ref::<Snapshot>() {
            Some(snapshot) => snapshot.data.clone(),
            None if request.rows.row_count() == 0 => Arc::default(),
            None => {
                self.frame.set_row_data(
                    0,
                    TableFrame {
                        error: "请使用 table::rows 创建表格快照".into(),
                        ..Default::default()
                    },
                );
                return;
            }
        };
        queue.push(worker::Job::new(
            self.id,
            self.generation.get(),
            request,
            rows,
            self.page_icons.borrow().clone(),
            &self.sizes.borrow(),
        ));
    }
}

fn publish(id: u64, generation: u64, mut frame: TableFrame, input: PixelInput, details: Option<worker::Details>) -> bool {
    let surface = SURFACES.with_borrow(|all| all.get(&id).and_then(Weak::upgrade));
    if let Some(surface) = surface.filter(|s| s.generation.get() == generation) {
        surface.layout_frame(input, &mut frame);
        surface.details.replace(details);
        surface.frame.set_row_data(0, frame);
        return true;
    }
    false
}

#[cfg(test)]
pub(crate) fn latest_frame() -> Option<TableFrame> {
    SURFACES.with_borrow(|all| {
        all.values()
            .filter_map(Weak::upgrade)
            .max_by_key(|surface| surface.id)?
            .frame
            .row_data(0)
    })
}

pub fn install(app: &AppWindow) {
    let queue = Rc::new(worker::Queue::start());
    let bridge = app.global::<TableBridge>();
    bridge.on_open(Surface::open);
    bridge.on_detail(|model, x, y| {
        let _ = model.row_data_tracked(0);
        model.as_any().downcast_ref::<Surface>().and_then(|surface| {
            let details = surface.details.borrow();
            let details = details.as_ref()?;
            let (row, col) = surface.layout.borrow().as_ref()?.overflow_hit(&details.pairs, x, y)?;
            let line = if row == 0 { &details.headers } else { details.rows.get(row - 1)? };
            Some(SharedString::from(line.get(col)?.as_str()))
        }).unwrap_or_default()
    });
    resize::install(&bridge, queue.clone());
    bridge.on_submit(move |model, request| {
        if let Some(surface) = model.as_any().downcast_ref::<Surface>() {
            surface.submit(request, &queue, false);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_rows_reuse_models_and_eviction_keeps_existing_references_valid() {
        let data = rows((0..130).map(|i| vec![i.to_string()]).collect());
        let first = data.row_data(0).unwrap();
        assert_eq!(first, data.row_data(0).unwrap());
        let recycled = data.row_data(128).unwrap();
        assert_eq!(recycled.row_data(0).unwrap().as_str(), "128");
        assert_eq!(first.row_data(0).unwrap().as_str(), "0");
        assert!(data.row_data(130).is_none());
    }

    #[test]
    fn snapshot_is_shared_with_worker() {
        let rows = rows(vec![vec!["测试".into()]]);
        let snapshot = rows.as_any().downcast_ref::<Snapshot>().unwrap();
        let data = snapshot.data.clone();
        assert!(Arc::ptr_eq(&data, &snapshot.data));
        assert_eq!(data[0][0], "测试");
    }
}
