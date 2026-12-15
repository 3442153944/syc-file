//! 原生滑块代表目标位置，Grid 始终保存实际用于绘制、命中和编辑的位置。
//! 时间单位为毫秒，坐标为物理像素。无任务队列，无需生成中间图像。
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

/// One Euro 对位置、导数分别做一阶低通。时间来自输入事件，避免滤波强度随刷新率改变。
#[derive(Default)]
struct OneEuro {
    raw: f64,
    value: f64,
    speed: f64,
}
impl OneEuro {
    fn update(&mut self, raw: f64, dt: f64, scale: f64) -> f64 {
        if !(dt > 0. && dt <= 0.25) {
            *self = Self {
                raw,
                value: raw,
                speed: 0.,
            };
            return raw;
        }
        let alpha = |hz: f64| {
            let k = std::f64::consts::TAU * hz * dt;
            k / (1. + k)
        };
        let speed = (raw - self.raw) / scale.max(1.) / dt;
        self.raw = raw;
        self.speed += alpha(4.) * (speed - self.speed);
        // 以滑块 CSS 像素/秒计速。慢移时压制往返抖动，快速定位时提高截止频率。
        let cutoff = 2.0 + 0.18 * self.speed.abs();
        self.value += alpha(cutoff) * (raw - self.value);
        self.value
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
#[derive(Default)]
pub struct ScrollMotion {
    filter: [OneEuro; 2],
    scale: [f64; 2],
    last_input: Option<f64>,
    filtered: [f64; 2],
    from: [u32; 2],
    to: [u32; 2],
    start: f64,
    last_sample: f64,
    duration: f64,
    // 已采样的瞬时速度和本段起始斜率。单位分别为物理像素/毫秒、归一化位移。
    velocity: [f64; 2],
    slope: [f64; 2],
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl ScrollMotion {
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen(constructor))]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_scale(&mut self, x: f64, y: f64) {
        self.scale = [x, y];
        self.last_input = None;
    }

    pub fn destination(&self) -> Vec<u32> {
        self.to.to_vec()
    }

    pub fn active(&self) -> bool {
        self.duration > 0.
    }

    pub fn cancel(&mut self) {
        self.duration = 0.;
        self.last_input = None;
        self.velocity = [0.; 2];
    }

    /// 新目标只替换终点，以屏幕上实际使用的坐标为起点。连续事件可能恰好在
    /// 每次显示回调之前到达，保留上一次采样时间，避免每次重新计时导致原地不动。
    pub fn target(&mut self, x: u32, y: u32, to_x: u32, to_y: u32, now: f64, duration: f64) {
        if self.active() && self.to == [to_x, to_y] {
            return;
        }
        let continuing = self.active() && now - self.last_sample < duration;
        self.start = if continuing {
            self.last_sample.clamp(now - 20., now)
        } else {
            now
        };
        self.last_sample = self.start;
        self.from = [x, y];
        self.to = [to_x, to_y];
        if !continuing {
            self.last_input = None;
        }
        let dt = self
            .last_input
            .replace(now)
            .map_or(0., |prev| (now - prev) * 0.001);
        self.filtered = std::array::from_fn(|i| {
            let from = self.from[i] as f64;
            let raw = self.to[i] as f64;
            let value = self.filter[i]
                .update(raw, dt, self.scale[i])
                .clamp(from.min(raw), from.max(raw));
            // 同向连续输入时限制滤波滞后，避免滤波点落到视口后面导致反复刹车。
            // 反向微抖保留完整滤波效果，并且始终限制在当前坐标与目标之间。
            if (raw - from) * self.velocity[i] > 0. {
                let limit = (raw - from).abs() * 0.3;
                value.clamp(raw - limit, raw + limit)
            } else {
                value
            }
        });
        // 手部短暂停顿时上一段可能仍在减速。沿同方向接续时继承实际速度，
        // 不再每收到一个新坐标就恢复到二次缓出的最大起步速度。
        self.slope = std::array::from_fn(|i| {
            let delta = self.filtered[i] - self.from[i] as f64;
            if delta == 0. {
                return 0.;
            }
            if !continuing {
                return 2.;
            }
            (self.velocity[i] * duration / delta).clamp(0., 2.)
        });
        self.duration = if self.from == self.to {
            0.
        } else {
            duration.clamp(0., 250.)
        };
    }

    /// 以三次 Hermite 曲线连接起始速度和零终速。起始斜率限制在单调区间，
    /// 反向时从零开始，不沿旧方向漂移。按实际时间直接求值，跳过迟到的采样。
    pub fn sample(&mut self, now: f64) -> Vec<u32> {
        if !self.active() {
            return self.to.to_vec();
        }
        self.last_sample = self.last_sample.max(now);
        let t = ((self.last_sample - self.start) / self.duration).clamp(0., 1.);
        let pos: [u32; 2] = std::array::from_fn(|i| {
            let from = self.from[i] as f64;
            let delta = self.filtered[i] - from;
            // 在同一时间窗内收齐滤波残差，起止速度均为零。无需依赖滑块松手事件。
            let residual = self.to[i] as f64 - self.filtered[i];
            let s = self.slope[i];
            let factor = t * (s + t * ((3. - 2. * s) + t * (s - 2.)));
            self.velocity[i] = (residual * 12. * t * t * (1. - t)
                + delta * (1. - t) * (s + (6. - 3. * s) * t))
                / self.duration;
            (from + delta * factor + residual * t * t * t * (4. - 3. * t)).round() as u32
        });
        if pos == self.to {
            self.cancel()
        }
        pos.to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn thumb_interpolation_is_time_based() {
        let mut motion = ScrollMotion::new();
        for hz in [60., 90., 120., 144.] {
            motion.target(0, 0, 80, 800, 0., 96.);
            let mut y = 0;
            let mut frames = 0;
            while motion.active() {
                frames += 1;
                let pos = motion.sample(frames as f64 * 1000. / hz);
                assert!(pos[1] > y && pos[1] <= 800);
                assert!(pos[0].abs_diff(pos[1] / 10) <= 1);
                y = pos[1];
                assert!(frames <= 14);
            }
            assert_eq!(y, 800);
        }
    }
    #[test]
    fn rapid_targets_do_not_restart_from_zero() {
        let mut motion = ScrollMotion::new();
        let mut y = 0;
        for i in 0..30 {
            let now = i as f64 * 16.;
            motion.target(0, y, 0, (i + 1) * 800, now, 96.);
            let next = motion.sample(now)[1];
            if i > 0 {
                assert!(next > y)
            }
            y = next;
        }
        motion.target(0, y, 0, 10, 480., 96.);
        assert!(motion.sample(481.)[1] < y);
        assert_eq!(motion.sample(600.), [0, 10]);
        assert!(!motion.active());
    }

    #[test]
    fn one_euro_tracks_fast_motion_and_attenuates_jitter() {
        let mut slow = OneEuro::default();
        let mut fast = OneEuro::default();
        for _ in 0..8 {
            slow.update(800., 0.016, 800.);
            slow.update(0., 0.016, 800.);
        }
        assert!(slow.value > 0. && slow.value < 400.);
        let fast_ratio = fast.update(80_000., 0.016, 800.) / 80_000.;
        assert!(fast_ratio > 0.96);
    }

    #[test]
    fn thumb_micro_pauses_reverse_and_settle() {
        let mut motion = ScrollMotion::new();
        motion.set_scale(14., 800.);
        let mut y = 0;
        for (now, goal) in [
            (0., 800),
            (20., 1600),
            (60., 2400),
            (125., 1600),
            (205., 800),
        ] {
            motion.target(0, y, 0, goal, now, 96.);
            for dt in [8., 16.] {
                let next = motion.sample(now + dt)[1];
                assert!((y.min(goal)..=y.max(goal)).contains(&next));
                y = next;
            }
        }
        assert_eq!(motion.sample(301.), [0, 800]);
        assert!(!motion.active());
        motion.target(0, 800, 0, 1600, 310., 96.);
        assert_eq!(motion.filtered[1], 1600.);
    }
}
