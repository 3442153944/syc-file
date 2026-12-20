//! 只统计到 Slint 模型更新为止，不把投递频率当作屏幕刷新率。
use std::{cell::RefCell, sync::OnceLock, time::{Duration, Instant}};

pub(super) struct Timing(Option<[Instant; 4]>);

impl Timing {
    pub fn start() -> Self {
        static ENABLED: OnceLock<bool> = OnceLock::new();
        let enabled = *ENABLED.get_or_init(|| std::env::var("FILESYNC_TABLE_TIMING").as_deref() == Ok("1"));
        Self(enabled.then(|| [Instant::now(); 4]))
    }

    pub fn mark(&mut self, index: usize) {
        if let Some(points) = &mut self.0 { points[index] = Instant::now(); }
    }

    pub fn published(self) {
        let Some([requested, started, submitted, copied]) = self.0 else { return };
        let now = Instant::now();
        STATS.with_borrow_mut(|s| {
            let times = [started - requested, submitted - started, copied - submitted, now - copied];
            for (sum, time) in s.sums.iter_mut().zip(times) { *sum += time; }
            s.peak = s.peak.max(now - requested);
            s.count += 1;
            if s.count < 60 { return; }
            let [queue, draw, read, ui] = s.sums.map(|d| d.as_secs_f64() * 1000. / s.count as f64);
            let peak = s.peak.as_secs_f64() * 1000.;
            crate::diagnostics::record("INFO", "表格", format!(
                "最近 60 帧平均耗时（ms） 排队 {queue:.2} · 排版提交 {draw:.2} · 等待回读及复制 {read:.2} · UI 投递 {ui:.2} · 端到端峰值 {peak:.2}"
            ));
            *s = Stats::default();
        });
    }
}

#[derive(Default)]
struct Stats {
    sums: [Duration; 4],
    peak: Duration,
    count: u32,
}

thread_local! {
    static STATS: RefCell<Stats> = RefCell::default();
}
