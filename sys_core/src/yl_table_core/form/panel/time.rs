//! 时间滚轮只更新日期时间草稿。中心行固定，手指拖动改变连续偏移，
//! 点击和松手时按单调时钟把选中的刻度对齐中心，不在相邻列之间进位。
use super::{Action::*, FormPanel};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

pub(super) const ROW: f64 = 30.;
pub(super) const VISIBLE: f64 = 7.;
#[derive(Default, Clone, Copy)]
pub(super) struct Wheel {
    // 单位是行。正数表示目标刻度当前仍在中心下方。
    offset: f64,
    origin: f64,
    start: Option<f64>,
    moving: bool,
    remainder: f64,
}
impl Wheel {
    fn settle(&mut self) {
        self.origin = self.offset;
        self.start = None;
        self.moving = self.offset.abs() > 0.0001;
        if !self.moving {
            self.offset = 0.;
        }
    }
    fn sample(&mut self, now: f64, reduced: bool) -> bool {
        if !self.moving {
            return false;
        }
        let start = *self.start.get_or_insert(now);
        let ms = 115. + self.origin.abs().min(4.) * 22.;
        let t = if reduced {
            1.
        } else {
            ((now - start) / ms).clamp(0., 1.)
        };
        self.offset = self.origin * (1. - t).powi(3);
        self.moving = t < 1.;
        true
    }
}
fn wrap(index: usize, value: i32) -> i32 {
    value.rem_euclid(if index == 3 { 24 } else { 60 })
}

impl FormPanel {
    pub(super) fn time_top(&self) -> f64 {
        if self.range {
            70.
        } else {
            36.
        }
    }
    pub(super) fn time_layout(&mut self) {
        let top = self.time_top() as i32;
        let width = self.width as i32;
        let unit = width / 3;
        for i in 0..3 {
            let x = i * unit;
            self.add(
                x,
                top - 34,
                unit,
                32,
                ["时", "分", "秒"][i as usize],
                false,
                Label,
            );
            let index = i as usize + 3;
            let offset = self.wheels[i as usize].offset;
            // 运动中可跨过零点。按当前显示位置只生成窗口内的数字和两端的部分行。
            let first = (-offset).floor() as i32 - 3;
            for delta in first..=first + 7 {
                let y = top + ((3. + delta as f64 + offset) * ROW).round() as i32;
                if y >= top + 210 || y + 30 <= top {
                    continue;
                }
                let n = wrap(index, self.dates[self.end].0[index] + delta);
                self.add(
                    x,
                    y,
                    unit,
                    30,
                    format!("{n:02}"),
                    (y - top - 90).abs() < 15,
                    Time(index, delta),
                );
            }
        }
    }
    pub(super) fn time_pick(&mut self, index: usize, delta: i32) {
        let value = &mut self.dates[self.end].0[index];
        *value = wrap(index, *value + delta);
        let wheel = &mut self.wheels[index - 3];
        wheel.offset = (wheel.offset + delta as f64).clamp(-7., 7.);
        wheel.settle();
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl FormPanel {
    /// 命中时锁住当前列，拖出列边界后仍然操作最初按下的时间单位。
    pub fn time_column(&self, x: f64, y: f64) -> i32 {
        if !self.time_view
            || x < 0.
            || x >= self.width
            || y < self.time_top()
            || y >= self.time_top() + ROW * VISIBLE
        {
            return -1;
        }
        ((x / (self.width / 3.).floor()).floor() as i32).min(2)
    }
    pub fn time_drag(&mut self, col: usize, dy: f64, release: bool) {
        if !self.time_view || col >= 3 || !dy.is_finite() {
            return;
        }
        let wheel = &mut self.wheels[col];
        wheel.moving = false;
        wheel.remainder = 0.;
        wheel.offset += dy.clamp(-30000., 30000.) / ROW;
        let rows = wheel.offset.round();
        wheel.offset -= rows;
        let value = &mut self.dates[self.end].0[col + 3];
        *value = wrap(col + 3, *value - rows as i32);
        if release {
            wheel.settle();
        }
        self.layout();
    }
    pub fn time_scroll(&mut self, col: usize, pixels: f64) {
        if !self.time_view || col >= 3 || !pixels.is_finite() {
            return;
        }
        // 鼠标一格常产生数十到上百像素。小增量来自触摸板，积累到一格再滚动。
        let wheel = &mut self.wheels[col];
        wheel.remainder += pixels.clamp(-ROW, ROW) / ROW;
        let n = wheel.remainder.trunc() as i32;
        if n != 0 {
            wheel.remainder -= n as f64;
            self.time_pick(col + 3, n);
            self.layout();
        }
    }
    pub fn sample_time(&mut self, now: f64, reduced: bool) -> bool {
        if !self.time_view {
            return false;
        }
        let mut changed = false;
        for wheel in &mut self.wheels {
            changed |= wheel.sample(now, reduced);
        }
        if changed {
            self.layout();
        }
        changed
    }
}
