//! 日历的浏览月份与已选日期分离，翻页不会写入数据。所有坐标使用逻辑像素。
use super::{Action::*, FormPanel, Stamp};

impl FormPanel {
    pub(super) fn max_scroll(&self) -> f64 {
        self.count().saturating_sub(7) as f64 * 32.
    }
    pub(super) fn index_at(&self, x: f64, y: f64) -> Option<usize> {
        if x < 0. || y < 0. || x >= self.width || y >= self.height {
            return None;
        }
        self.buttons.iter().position(|b| {
            let [l, t, w, h] = b.bounds;
            if matches!(b.action, Time(..)) && self.time_column(x, y) < 0 {
                return false;
            }
            if self.kind == "select"
                && matches!(b.action, Choose(_) | Label)
                && (y < 4. || y >= 228.)
            {
                return false;
            }
            x >= l && x < l + w && y >= t && y < t + h
        })
    }
    pub(super) fn layout(&mut self) {
        self.buttons.clear();
        self.hover = None;
        if self.kind == "select" {
            self.width = 254.;
            let start = (self.scroll / 32.).floor() as usize;
            let n = self.count();
            if n == 0 {
                self.add(4, 4, 246, 32, "暂无匹配选项", false, Label);
            }
            // 上下两端可各露出部分行。只构造覆盖窗口的行，末尾不保留上一屏的点击区域。
            for i in start..n.min(start + 8) {
                let option = self.choice(i);
                let (label, disabled, selected) = (
                    option.label.clone(),
                    option.disabled,
                    if self.multiple {
                        self.selected
                            .as_array()
                            .is_some_and(|v| v.contains(&option.value))
                    } else {
                        option.value == self.selected
                    },
                );
                self.add(
                    4,
                    4 + i as i32 * 32 - self.scroll.round() as i32,
                    if n > 7 { 234 } else { 246 },
                    32,
                    label.clone(),
                    selected,
                    if disabled { Label } else { Choose(label) },
                );
            }
            let mut y = 4 + n.clamp(1, 7) as i32 * 32;
            if self.create && (!self.multiple || !self.query.trim().is_empty()) {
                self.add(
                    4,
                    y,
                    246,
                    32,
                    if self.multiple {
                        "添加当前输入"
                    } else {
                        "输入新选项"
                    },
                    false,
                    Create,
                );
                y += 32;
            }
            if self.multiple {
                let count = self.selected.as_array().map_or(0, Vec::len);
                self.add(
                    4,
                    y + 4,
                    110,
                    30,
                    format!("已选 {count} 项"),
                    false,
                    Outside,
                );
                self.add(123, y + 4, 57, 30, "取消", false, Cancel);
                self.add(185, y + 4, 65, 30, "确定", true, Apply);
                y += 38;
            }
            self.height = (y + 4) as f64;
            return;
        }
        if self.time_view {
            self.time_layout();
            self.time_footer();
            return;
        }
        let calendar = matches!(self.kind.as_str(), "date" | "datetime");
        let dual = self.range && calendar;
        let left = if dual { 88 } else { 0 };
        self.width = if dual { 536. } else { 224. };
        if dual {
            for (i, name) in [
                "今日", "三天", "七天", "本周", "本月", "三月", "半年", "一年",
            ]
            .iter()
            .enumerate()
            {
                self.add(
                    4,
                    5 + i as i32 * 31,
                    80,
                    30,
                    *name,
                    false,
                    Shortcut(i as i32),
                );
            }
        }
        for p in 0..if dual { 2 } else { 1 } {
            let mut month = self.cursor;
            month.shift(p);
            let [year, m, ..] = month.0;
            let x = left + p * 224;
            for (dx, name, n) in [(4, "«", -12), (26, "‹", -1), (176, "›", 1), (198, "»", 12)]
            {
                self.add(x + dx, 3, 22, 34, name, false, Shift(n));
            }
            let title = if calendar {
                format!("{year}年 {m}月")
            } else {
                format!("{year}年")
            };
            self.add(x + 48, 3, 128, 34, title, false, Label);
            if !calendar {
                for i in 0..12 {
                    let (name, delta) = if self.kind == "month" {
                        (format!("{} 月", i + 1), i + 1 - m)
                    } else {
                        ((year + i - 5).to_string(), (i - 5) * 12)
                    };
                    self.add(
                        4 + i % 3 * 72,
                        46 + i / 3 * 40,
                        72,
                        38,
                        name,
                        delta == 0,
                        Pick(delta),
                    );
                }
                break;
            }
            for (i, name) in ["日", "一", "二", "三", "四", "五", "六"]
                .iter()
                .enumerate()
            {
                self.add(x + 14 + i as i32 * 28, 46, 28, 26, *name, false, Label);
            }
            let offset = (month.first_weekday() + 1) % 7;
            for k in 0..42 {
                let day = k - offset + 1;
                let mut date = month;
                date.0[2] = 1;
                date.add_days(day - 1);
                let inside = (1..=month.days()).contains(&day);
                let chosen = inside
                    && self.filled
                    && (date.0[..3] == self.dates[0].0[..3]
                        || self.range && self.end == 0 && date.0[..3] == self.dates[1].0[..3]);
                let action = if !inside {
                    Outside
                } else if p == 0 {
                    Day(day)
                } else {
                    NextDay(day)
                };
                self.add(
                    x + 14 + k % 7 * 28,
                    74 + k / 7 * 29,
                    28,
                    29,
                    date.0[2].to_string(),
                    chosen,
                    action,
                );
            }
        }
        self.height = if calendar { 258. } else { 212. };
        if self.kind == "datetime" {
            self.time_footer();
        }
    }

    // 切换视图时保持面板的宽高和锚点，日期与时间共用同一对起止值。
    fn time_footer(&mut self) {
        if self.range {
            let y = if self.time_view { 2 } else { 258 };
            for i in 0..2 {
                self.add(
                    8 + i as i32 * 262,
                    y,
                    258,
                    30,
                    format!(
                        "{} {}",
                        if i == 0 { "起" } else { "止" },
                        self.dates[i].format("datetime")
                    ),
                    self.end == i,
                    End(i),
                );
            }
        }
        let y = if self.range { 292 } else { 258 };
        self.add(
            4,
            y,
            76,
            30,
            if self.time_view {
                "选择日期"
            } else {
                "选择时间"
            },
            false,
            TimeView,
        );
        self.add(self.width as i32 - 138, y, 60, 30, "取消", false, Cancel);
        self.add(self.width as i32 - 72, y, 64, 30, "确定", true, Apply);
        self.height = (y + 38) as f64;
    }

    pub(super) fn pick(&mut self, picked: Stamp) -> Option<String> {
        self.dates[self.end].0[..3].copy_from_slice(&picked.0[..3]);
        self.filled = true;
        if self.range && self.end == 0 {
            self.end = 1;
            return None;
        }
        if self.range && self.dates[0].0[..3] > self.dates[1].0[..3] {
            self.dates.swap(0, 1)
        }
        self.end = 0;
        self.commit_dates()
    }
    fn commit_dates(&self) -> Option<String> {
        if self.kind == "datetime" {
            return None;
        }
        let first = self.dates[0].format(&self.kind);
        Some(if self.range {
            format!("{first} ~ {}", self.dates[1].format(&self.kind))
        } else {
            first
        })
    }
    pub(super) fn shortcut(&mut self, i: i32) -> Option<String> {
        let mut a = self.today;
        let mut b = self.today;
        match i {
            1 => a.add_days(-2),
            2 => a.add_days(-6),
            3 => {
                a.add_days(-(a.first_weekday() + a.0[2] - 1) % 7);
                b = a;
                b.add_days(6);
            }
            4 => {
                a.0[2] = 1;
                b.0[2] = b.days();
            }
            5..=7 => {
                a.shift(-[3, 6, 12][(i - 5) as usize]);
                a.add_days(1);
            }
            _ => {}
        }
        self.dates[0].0[..3].copy_from_slice(&a.0[..3]);
        self.dates[1].0[..3].copy_from_slice(&b.0[..3]);
        self.end = 0;
        self.filled = true;
        self.cursor = a;
        self.invalid_input = false;
        self.commit_dates()
    }
}
