//! 使用轻量白底面板。日期区间用连续浅色带连接，两个端点用实色区分。
use super::{Action::*, FormPanel};
use wasm_bindgen::prelude::*;
use web_sys::CanvasRenderingContext2d as Context;

fn rounded(
    ctx: &Context,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    r: f64,
    color: &str,
) -> Result<(), JsValue> {
    ctx.set_fill_style_str(color);
    ctx.begin_path();
    ctx.move_to(x + r, y);
    ctx.arc_to(x + w, y, x + w, y + h, r)?;
    ctx.arc_to(x + w, y + h, x, y + h, r)?;
    ctx.arc_to(x, y + h, x, y, r)?;
    ctx.arc_to(x, y, x + w, y, r)?;
    ctx.fill();
    Ok(())
}

#[wasm_bindgen]
impl FormPanel {
    pub fn paint(&self, ctx: &Context, scale: f64) -> Result<(), JsValue> {
        ctx.set_transform(scale, 0., 0., scale, 0., 0.)?;
        ctx.set_fill_style_str("#ffffff");
        ctx.fill_rect(0., 0., self.width, self.height);
        let select = self.kind == "select";
        let dual = self.width > 500.;
        if self.time_view {
            let top = self.time_top();
            let col = (self.width / 3.).floor();
            ctx.set_fill_style_str("#edf0f4");
            for x in [col, col * 2.] {
                ctx.fill_rect(x, top, 1., 210.);
            }
            ctx.fill_rect(0., top - 1., self.width, 1.);
            ctx.fill_rect(0., top + 210., self.width, 1.);
            ctx.set_fill_style_str("#edf5ff");
            ctx.fill_rect(0., top + 90., self.width, 30.);
        } else if !select {
            ctx.set_fill_style_str("#e9edf3");
            ctx.fill_rect(0., 39., self.width, 1.);
            if dual {
                ctx.fill_rect(88., 0., 1., 258.);
                ctx.fill_rect(312., 0., 1., 258.);
            }
        }
        ctx.set_text_baseline("middle");
        let mut preview = self.dates;
        let mut awaiting = self.end == 1;
        if self.range && awaiting {
            if let Some(button) = self.hover.and_then(|i| self.buttons.get(i)) {
                if let Day(d) | NextDay(d) = button.action {
                    let mut end = self.cursor;
                    if matches!(button.action, NextDay(_)) {
                        end.shift(1)
                    }
                    end.0[2] = d;
                    preview[1] = end;
                    if preview[1].0 < preview[0].0 {
                        preview.swap(0, 1)
                    }
                    awaiting = false;
                }
            }
        }
        for (i, b) in self.buttons.iter().enumerate() {
            let [x, y, w, h] = b.bounds;
            // 滚动时只裁剪选项，底部操作栏保持固定，防止半行选项覆盖确认按钮。
            let option = select && matches!(b.action, Choose(_) | Label);
            if option {
                ctx.save();
                ctx.begin_path();
                ctx.rect(0., 4., self.width, 224.);
                ctx.clip();
            }
            let hover = self.hover == Some(i) && !matches!(b.action, Label | Outside);
            let center = x + w / 2.;
            let mid = y + h / 2.;
            if matches!(b.action, Time(..)) {
                let top = self.time_top();
                ctx.save();
                ctx.begin_path();
                ctx.rect(0., top, self.width, 210.);
                ctx.clip();
                if hover && !b.selected {
                    rounded(ctx, x + 4., y + 1., w - 8., h - 2., 4., "#f2f6fb")?;
                }
                let distance = (mid - top - 105.).abs();
                ctx.set_fill_style_str(if b.selected {
                    "#1677ee"
                } else if distance > 75. {
                    "#abb4c3"
                } else {
                    "#59677e"
                });
                ctx.set_text_align("center");
                ctx.set_font(if b.selected {
                    "600 15px system-ui, sans-serif"
                } else {
                    "14px system-ui, sans-serif"
                });
                ctx.fill_text_with_max_width(&b.label, center, mid, w - 4.)?;
                ctx.restore();
                continue;
            }
            let mut color = match b.action {
                Outside => "#c4cad5",
                Label if select => "#abb4c3",
                Label if y == 46. => "#8c96a6",
                Shift(_) => "#a5afbf",
                TimeView => "#1976dc",
                _ => "#374151",
            };
            if let Day(d) | NextDay(d) = b.action {
                let mut date = self.cursor;
                if matches!(b.action, NextDay(_)) {
                    date.shift(1)
                }
                date.0[2] = d;
                let day = &date.0[..3];
                let in_band = self.filled
                    && self.range
                    && !awaiting
                    && day >= &preview[0].0[..3]
                    && day <= &preview[1].0[..3];
                if in_band {
                    let l = if day == &preview[0].0[..3] { center } else { x };
                    let r = if day == &preview[1].0[..3] {
                        center
                    } else {
                        x + w
                    };
                    ctx.set_fill_style_str("#e9f3ff");
                    ctx.fill_rect(l, mid - 12., r - l, 24.);
                }
                if b.selected || hover {
                    rounded(
                        ctx,
                        center - 12.,
                        mid - 12.,
                        24.,
                        24.,
                        3.,
                        if b.selected { "#2789fa" } else { "#ddecff" },
                    )?;
                    if b.selected {
                        color = "#ffffff"
                    }
                }
                if day == &self.today.0[..3] {
                    rounded(
                        ctx,
                        center + 7.,
                        mid - 12.,
                        5.,
                        5.,
                        2.5,
                        if b.selected { "#ffffff" } else { "#2789fa" },
                    )?;
                }
            } else if b.selected || hover {
                let primary = b.action == Apply;
                rounded(
                    ctx,
                    x + 1.,
                    y + 1.,
                    w - 2.,
                    h - 2.,
                    4.,
                    if primary {
                        "#2789fa"
                    } else if b.selected {
                        "#eaf4ff"
                    } else {
                        "#f1f6fd"
                    },
                )?;
                color = if primary { "#ffffff" } else { "#1976dc" };
            }
            if let Shift(n) = b.action {
                let dir = n.signum() as f64;
                ctx.set_stroke_style_str(if hover { "#2789fa" } else { "#b2bbcb" });
                ctx.set_line_width(1.55);
                ctx.set_line_cap("round");
                let offsets: &[f64] = if n.abs() == 12 { &[-2.6, 2.6] } else { &[0.] };
                for offset in offsets {
                    let cx = center + offset;
                    ctx.begin_path();
                    ctx.move_to(cx - dir * 1.6, mid - 3.5);
                    ctx.line_to(cx + dir * 1.6, mid);
                    ctx.line_to(cx - dir * 1.6, mid + 3.5);
                    ctx.stroke();
                }
                continue;
            }
            if option && self.multiple && b.selected {
                ctx.set_stroke_style_str("#1976dc");
                ctx.set_line_width(1.7);
                ctx.begin_path();
                ctx.move_to(x + w - 23., mid);
                ctx.line_to(x + w - 19., mid + 4.);
                ctx.line_to(x + w - 12., mid - 4.);
                ctx.stroke();
            }
            let left =
                (select && !matches!(b.action, Apply | Cancel)) || matches!(b.action, Shortcut(_));
            ctx.set_font(if select {
                "14px system-ui, sans-serif"
            } else if y == 3. {
                "500 14px system-ui, sans-serif"
            } else {
                "13px system-ui, sans-serif"
            });
            ctx.set_text_align(if left { "left" } else { "center" });
            ctx.set_fill_style_str(color);
            ctx.fill_text_with_max_width(
                &b.label,
                if left { x + 12. } else { center },
                mid + 0.5,
                if option && self.multiple {
                    w - 44.
                } else if left {
                    w - 24.
                } else {
                    w - 2.
                },
            )?;
            if option {
                ctx.restore();
            }
        }
        if self.max_scroll() > 0. {
            let track = self.track();
            rounded(ctx, self.width - 8., track[0], 5., track[1], 2.5, "#bdc7d5")?;
        }
        Ok(())
    }
}
