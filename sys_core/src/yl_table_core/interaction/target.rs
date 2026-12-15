//! 两个后端共用可见区域遍历、裁剪、选区、控件和 Render 计划。
//! GPU 直接写入实例缓存。软件路径只导出一帧可见图元，不复制离屏业务记录。
use super::{Decoration, Grid};
use crate::yl_table_core::{Cell, TableRenderer};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;
pub(super) enum Target<'a> {
    Gpu(&'a mut TableRenderer),
    Cpu(Vec<serde_json::Value>),
}
impl Target<'_> {
    pub(super) fn set_box(
        &mut self,
        r: u32,
        c: u32,
        cell: Cell,
        numeric: bool,
        kind: u8,
        error: Option<u32>,
        bounds: [i32; 8],
        focus: bool,
        align: [u8; 3],
        decoration: Decoration,
    ) {
        match self {
            Self::Gpu(g) => {
                g.set_box(
                    r, c, cell, numeric, kind, error, bounds, focus, align, decoration,
                );
            }
            Self::Cpu(out) => out.push(serde_json::json!([
                r,
                c,
                bounds,
                cell.text,
                cell.background,
                kind,
                error,
                focus,
                align,
                decoration
            ])),
        }
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl Grid {
    pub fn cpu_frame(&self, progress: u32) -> String {
        let mut target = Target::Cpu(vec![]);
        self.paint_target(&mut target, false, |_r, _c| {
            #[cfg(feature = "yl_table_demo")]
            let text = crate::yl_table_core::demo::value(_r, _c, progress);
            #[cfg(not(feature = "yl_table_demo"))]
            let text = {
                let _ = progress;
                String::new()
            };
            Ok::<_, std::convert::Infallible>(text)
        })
        .unwrap();
        let Target::Cpu(cells) = target else {
            unreachable!()
        };
        let s = &self.skin;
        serde_json::json!({"cells":cells,"line":s.line,"stroke":s.stroke,"focus":s.focus,"padding":s.padding,"star":s.star,"unit":s.unit,
            "origin":if self.geometry.is_none(){[self.y/self.height,self.x/self.width]}else{[0,0]}}).to_string()
    }
}
#[test]
fn software_visible() {
    let mut g = Grid::new(10000, 200, 120, 40).unwrap();
    g.scroll_to(0, 0, 240, 120);
    g.edit(1, 1, "中文".into());
    let data: serde_json::Value = serde_json::from_str(&g.cpu_frame(0)).unwrap();
    assert_eq!(data["cells"].as_array().unwrap().len(), 6);
    assert_eq!(data["cells"][3][3], "中文");
}
