//! 日历和时分秒共用一个草稿。范围两端分别保留时间，切换月份时自动夹取有效日期。
use super::date;

#[derive(Clone, Copy, Debug)]
pub(super) struct Stamp(pub [i32; 6]);
impl Stamp {
    pub fn parse(text: &str, kind: &str) -> Option<Self> {
        let raw = date::parse(text, kind).ok()?;
        let mut parts = [1, 1, 1, 0, 0, 0];
        for (dst, src) in parts.iter_mut().zip(raw.split(['-', ' ', ':'])) {
            *dst = src.parse().ok()?;
        }
        Some(Self(parts))
    }
    pub fn days(&self) -> i32 {
        let [y, m, ..] = self.0;
        match m {
            2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }
    pub fn first_weekday(&self) -> i32 {
        let [y, m, ..] = self.0;
        let year = y - 1;
        let mut days = year * 365 + year / 4 - year / 100 + year / 400;
        let mut month = *self;
        for i in 1..m {
            month.0[1] = i;
            days += month.days();
        }
        days % 7
    }
    pub fn shift(&mut self, months: i32) {
        let next = ((self.0[0] - 1) * 12 + self.0[1] - 1 + months).clamp(0, 9999 * 12 - 1);
        self.0[0] = next / 12 + 1;
        self.0[1] = next % 12 + 1;
        self.0[2] = self.0[2].min(self.days());
    }
    pub fn format(&self, kind: &str) -> String {
        let [y, m, d, h, i, s] = self.0;
        match kind {
            "year" => format!("{y:04}"),
            "month" => format!("{y:04}-{m:02}"),
            "datetime" => format!("{y:04}-{m:02}-{d:02} {h:02}:{i:02}:{s:02}"),
            _ => format!("{y:04}-{m:02}-{d:02}"),
        }
    }
}
impl Stamp {
    /// 快捷区间按本地日历日计算，跨月时让月份逻辑处理闰年，不经过 UTC。
    pub fn add_days(&mut self, n: i32) {
        for _ in 0..n.unsigned_abs() {
            if n > 0 {
                if self.0[2] < self.days() {
                    self.0[2] += 1
                } else if self.0[0] != 9999 || self.0[1] != 12 {
                    self.shift(1);
                    self.0[2] = 1
                }
            } else if self.0[2] > 1 {
                self.0[2] -= 1
            } else if self.0[0] != 1 || self.0[1] != 1 {
                self.shift(-1);
                self.0[2] = self.days()
            }
        }
    }
}
