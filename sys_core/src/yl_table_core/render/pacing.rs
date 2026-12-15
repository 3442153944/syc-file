use std::{num::NonZeroU32, time::Duration};

#[derive(Clone, Copy, Debug)]
pub enum Platform {
    Mobile,
    Desktop,
}

/// 宿主统一传入单调递增时间，网页可以直接使用 performance.now() 的时间基准。
/// 使用独立时钟可以让不同表格分别限帧，也便于测试时模拟高刷新率设备。
#[derive(Debug)]
pub(crate) struct FrameClock {
    platform: Platform,
    limit: Option<NonZeroU32>,
    last: Option<Duration>,
    pending: bool,
    active_until: Duration,
    deadline: Option<Duration>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Wait(Duration),
    Redraw,
    Reuse,
}

impl FrameClock {
    pub fn new(platform: Platform) -> Self {
        Self {
            platform,
            limit: None,
            last: None,
            pending: true,
            active_until: Duration::ZERO,
            deadline: None,
        }
    }

    /// 清空手动上限时恢复平台默认值。即使设置了最大帧率，静止时仍保留最后一帧。
    pub fn set_max_fps(&mut self, limit: Option<NonZeroU32>) {
        if self.limit != limit {
            self.limit = limit;
            self.deadline = self
                .last
                .and_then(|t| self.period().map(|d| t.saturating_add(d)));
        }
    }

    pub fn max_fps(&self) -> Option<u32> {
        let limit = self.limit.map(NonZeroU32::get);
        match self.platform {
            Platform::Mobile => Some(limit.unwrap_or(120).min(120)),
            Platform::Desktop => limit,
        }
    }

    /// 只有用户输入才延长高频采样窗口。后台结果、统计回调和缓存复用不能自行续期。
    /// 展示预算仍由实际提交的画面消耗，静止采样不会阻塞下一次交互。
    pub fn note_input(&mut self, now: Duration) {
        self.active_until = self
            .active_until
            .max(now.saturating_add(Duration::from_millis(500)));
    }

    pub fn keep_sampling(&self, now: Duration) -> bool {
        now < self.active_until
    }

    pub fn invalidate(&mut self) {
        self.pending = true;
    }

    /// 可见数据变化时宿主应立即重新查询。只有实际提交的绘制才消耗帧预算，
    /// 空闲时复用缓存不会让紧随其后的交互再等一个限帧周期。
    pub fn poll(&self, now: Duration) -> Decision {
        let Some(last) = self.last else {
            return Decision::Redraw;
        };
        if !self.pending {
            let remaining = Duration::from_secs(1).saturating_sub(now.saturating_sub(last));
            return if remaining.is_zero() {
                Decision::Reuse
            } else {
                Decision::Wait(remaining)
            };
        }
        if let (Some(target), Some(period)) = (self.deadline, self.period()) {
            // 浏览器帧时间可能被量化到 0.1 或 1 毫秒。只在边界附近提前放行，
            // 下一帧继续沿原时间轴推进，提前量不会累积成更高的平均刷新率。
            let remaining = target.saturating_sub(now);
            let tolerance = (period / 16).min(Duration::from_micros(500));
            if remaining > tolerance {
                return Decision::Wait(remaining);
            }
        }
        Decision::Redraw
    }

    fn period(&self) -> Option<Duration> {
        self.max_fps()
            .map(|fps| Duration::from_secs_f64(1. / fps as f64).max(Duration::from_nanos(1)))
    }

    pub(crate) fn submitted(&mut self, now: Duration) {
        // 短暂迟到的回调不重置相位。长时间停顿后以当前时间重新开始，避免补交旧帧。
        self.deadline = self.period().map(|period| {
            let previous = self
                .deadline
                .filter(|&time| now.saturating_sub(time) < period)
                .unwrap_or(now);
            previous.saturating_add(period)
        });
        self.last = Some(now);
        self.pending = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Decision::*;

    #[test]
    fn idle_delay_restarts_only_on_input() {
        for platform in [Platform::Desktop, Platform::Mobile] {
            let mut clock = FrameClock::new(platform);
            let ms = Duration::from_millis;
            assert!(!clock.keep_sampling(ms(0)));
            clock.note_input(ms(10));
            assert!(clock.keep_sampling(ms(509)));
            clock.note_input(ms(509));
            clock.submitted(ms(800));
            assert!(clock.keep_sampling(ms(1008)));
            assert!(!clock.keep_sampling(ms(1009)));
        }
    }

    #[test]
    fn mobile_limits_and_coalesces() {
        let mut c = FrameClock::new(Platform::Mobile);
        assert_eq!(c.max_fps(), Some(120));
        c.set_max_fps(NonZeroU32::new(240));
        c.submitted(Duration::ZERO);
        for _ in 0..50 {
            c.invalidate();
        }
        assert_eq!(
            c.poll(Duration::from_nanos(7_333_333)),
            Wait(Duration::from_millis(1))
        );
        assert_eq!(c.poll(Duration::from_nanos(8_333_334)), Redraw);
        c.set_max_fps(NonZeroU32::new(25));
        assert_eq!(
            c.poll(Duration::from_millis(39)),
            Wait(Duration::from_millis(1))
        );
        c.set_max_fps(None);
        assert_eq!(c.max_fps(), Some(120));
    }

    #[test]
    fn quantized_refresh_does_not_lose_every_third_frame() {
        for (hz, limit, expected) in [
            (120, 120, 1200),
            (144, 120, 1200),
            (120, 30, 300),
            (60, 120, 600),
        ] {
            let mut c = FrameClock::new(Platform::Mobile);
            c.set_max_fps(NonZeroU32::new(limit));
            let mut draws = 0;
            for i in 0..hz * 10 {
                let time = Duration::from_millis((i * 1000 + hz / 2) / hz);
                c.invalidate();
                if c.poll(time) == Redraw {
                    c.submitted(time);
                    draws += 1;
                }
            }
            assert_eq!(draws, expected, "回调 {hz} Hz，上限 {limit}");
        }
    }

    #[test]
    fn desktop_idle_and_uncapped_wakeup() {
        let mut c = FrameClock::new(Platform::Desktop);
        assert_eq!(c.poll(Duration::ZERO), Redraw);
        c.submitted(Duration::ZERO);
        assert_eq!(c.poll(Duration::ZERO), Wait(Duration::from_secs(1)));
        c.invalidate();
        assert_eq!(c.poll(Duration::ZERO), Redraw);
        c.submitted(Duration::ZERO);
        c.set_max_fps(NonZeroU32::new(1));
        assert_eq!(c.poll(Duration::from_secs(1)), Reuse);
        c.invalidate();
        assert_eq!(c.poll(Duration::from_secs(1)), Redraw);
    }
}
