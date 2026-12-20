//! 表格后台可能已经在绘制其他页面，命中测试只使用前台已显示帧的布局。
use super::{Surface, TableFrame, worker};
use slint::{Model, ModelExt, ModelRc};
use sys_core::yl_table_core::PixelInput;
pub(super) use sys_core::yl_table_core::{PixelLayout as Layout, PixelSizes as Sizes};

impl Surface {
    pub(super) fn layout_frame(&self, input: PixelInput, frame: &mut TableFrame) {
        let mut cache = self.layout.borrow_mut();
        if !frame.error.is_empty() || Layout::update(&mut cache, input).is_err() {
            *cache = None;
            return;
        }
        if let Some(layout) = cache.as_ref() {
            let (header, first, edges) = layout.visible_rows();
            frame.row_height = header as f32;
            frame.first_row = first;
            frame.edges = ModelRc::from(edges.as_slice());
        }
    }
}

fn surface(model: &ModelRc<TableFrame>) -> Option<&Surface> {
    model.as_any().downcast_ref::<Surface>()
}

pub(super) fn install(bridge: &crate::TableBridge<'_>, queue: std::rc::Rc<worker::Queue>) {
    bridge.on_hit_row(|model, y| {
        if model.row_data_tracked(0).is_none_or(|f| f.row_height <= 0.) { return -1; }
        surface(&model).and_then(|s| s.layout.borrow().as_ref().map(|l| l.hit_row(y))).unwrap_or(-1)
    });
    bridge.on_resize_axis(|model, x, y| {
        let _ = model.row_data_tracked(0);
        surface(&model).and_then(|s| s.layout.borrow().as_ref()?.target(x, y)).map_or(0, |d| d.axis)
    });
    bridge.on_begin_resize(|model, x, y| {
        let Some(s) = surface(&model) else { return 0 };
        let drag = s.layout.borrow().as_ref().and_then(|l| l.target(x, y));
        let axis = drag.as_ref().map_or(0, |d| d.axis);
        s.sizes.borrow_mut().drag = drag;
        axis
    });
    bridge.on_drag_resize(move |model, x, y| {
        let Some(s) = surface(&model) else { return };
        let Some(request) = s.source.borrow().clone() else { return };
        let changed = s.sizes.borrow_mut().resize(x, y);
        if changed { s.submit(request, &queue, true); }
    });
    bridge.on_jump(|model, target| {
        let top = model.row_data(0).unwrap_or_default().top;
        surface(&model).and_then(|s| s.layout.borrow().as_ref().map(|l| l.jump(target, top))).unwrap_or(top)
    });
}
