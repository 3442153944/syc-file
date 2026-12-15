//! 控件动画统一使用宿主单调时钟（毫秒）。数据在点击时提交，动画仅修改显示，
//! 反向点击从当时的位置折返，迟到的帧直接跳到对应进度，不排队补画。
use super::FormTable;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[derive(Default, Clone, Copy)]
pub(super) struct Transition {
    start: f64,
    from: f64,
    to: f64,
    duration: f64,
}

impl Transition {
    fn new(now: f64, from: f64, to: f64, ms: f64) -> Self {
        Self {
            start: now,
            from,
            to,
            duration: ms * (to - from).abs().sqrt(),
        }
    }
    fn sample(self, now: f64) -> f64 {
        if self.duration <= 0. || now >= self.start + self.duration {
            return self.to;
        }
        let t = ((now - self.start) / self.duration).clamp(0., 1.);
        self.from + (self.to - self.from) * t * t * (3. - 2. * t)
    }
    fn control(self, now: f64) -> u8 {
        let p = self.sample(now);
        if p == 0. {
            2
        } else if p == 1. {
            3
        } else {
            8 + (p * 119.).round() as u8
        }
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl FormTable {
    /// 复用单个浮层。只有再次打开同一格时才继承未结束的收起进度。
    pub fn panel_transition(&mut self, open: bool, now: f64, resume: bool) {
        let from = if resume {
            self.panel_motion.sample(now)
        } else {
            0.
        };
        self.panel_motion = Transition::new(
            now,
            from,
            if open { 1. } else { 0. },
            if open { 160. } else { 120. },
        );
    }
    pub fn panel_fraction(&self, now: f64) -> f64 {
        self.panel_motion.sample(now)
    }

    /// 滑块两端沿用静态标识 2 和 3，中间的 8..=127 表示轨道位置，最高位仍留给禁用状态。
    pub fn animate_toggle(&mut self, index: u32, col: u32, now: f64) -> Result<u8, String> {
        let key = (index, col);
        let from = self
            .switches
            .get(&key)
            .map(|v| v.sample(now))
            .unwrap_or_else(|| {
                if self.control(index, col) == 3 {
                    1.
                } else {
                    0.
                }
            });
        self.toggle(index, col)?;
        let to = if self.control(index, col) == 3 {
            1.
        } else {
            0.
        };
        let transition = Transition::new(now, from, to, 180.);
        self.switches.insert(key, transition);
        Ok(transition.control(now))
    }

    /// 每个三元组为数据行、列、绘制标识。结束时明确交付静态标识，随后移除动画。
    pub fn switch_frames(&mut self, now: f64) -> Vec<u32> {
        let mut frames = Vec::with_capacity(self.switches.len() * 3);
        self.switches.retain(|&(row, col), motion| {
            frames.extend([row, col, motion.control(now) as u32]);
            now < motion.start + motion.duration
        });
        frames
    }
}
