//! 静态曲线直接绘入 Slint 的预乘位图。光标和提示框是独立的 Slint 覆盖层。
use crate::{PlotPoint, ProcessLayer};
use resvg::tiny_skia::{FillRule, LineJoin, Paint, PathBuilder, PixmapMut, Stroke, Transform};
use slint::{Color, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer};

pub(super) fn draw(
    width: i32,
    height: i32,
    stroke: f32,
    points: ModelRc<PlotPoint>,
    layers: ModelRc<ProcessLayer>,
    palette: ModelRc<Color>,
) -> Image {
    if points.row_count() < 2 || width <= 0 || height <= 0 {
        return Image::default();
    }
    let width = width.min(8192) as u32;
    let height = height.min(1024) as u32;
    let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
    let Some(mut target) = PixmapMut::from_bytes(pixels.make_mut_bytes(), width, height) else {
        return Image::default();
    };
    let data: Vec<_> = points.iter().collect();
    let x = |i: usize| data[i].x * width as f32;
    let y = |v: f32| (1. - v) * height as f32;
    let stacked = layers.row_count() > 0;
    let count = if stacked { layers.row_count() } else { 2 };
    let mut base = vec![0.0; data.len()];
    for i in 0..count {
        let Some(color) = palette.row_data(i) else { break };
        let values: Vec<f32> = match layers.row_data(i) {
            Some(layer) => layer.heights.iter().collect(),
            None => data.iter().map(|p| if i == 0 { p.first } else { p.second }).collect(),
        };
        if values.len() != data.len() {
            continue;
        }
        let mut paint = Paint::default();
        let mut area = PathBuilder::new();
        area.move_to(x(0), y(values[0]));
        for (j, &v) in values.iter().enumerate().skip(1) {
            area.line_to(x(j), y(v));
        }
        let line = if stacked { None } else { area.clone().finish() };
        if stacked {
            for j in (0..base.len()).rev() {
                area.line_to(x(j), y(base[j]));
            }
            base = values;
        } else {
            area.line_to(x(data.len() - 1), height as f32);
            area.line_to(x(0), height as f32);
        }
        area.close();
        if let Some(path) = area.finish() {
            paint.set_color_rgba8(color.red(), color.green(), color.blue(), if stacked { 204 } else { 26 });
            target.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        }
        if let Some(path) = line {
            paint.set_color_rgba8(color.red(), color.green(), color.blue(), color.alpha());
            let style = Stroke {
                width: stroke.max(1.),
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            target.stroke_path(&path, &paint, &style, Transform::identity(), None);
        }
    }
    Image::from_rgba8_premultiplied(pixels)
}
