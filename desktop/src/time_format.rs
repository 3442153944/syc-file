//! 接口保留原始时间，表格统一用本机时区显示到秒。
use chrono::{DateTime, Local, NaiveDateTime, Utc};

pub fn local(value: &str) -> String {
    let value = value.trim();
    const FORMAT: &str = "%Y-%m-%d %H:%M:%S";
    if value.is_empty() || value == "0" || value.starts_with("0001-01-01") {
        return "—".into();
    }
    if let Ok(number) = value.parse::<i64>() {
        // 监控使用 Unix 秒，部分历史数据使用毫秒。
        let date = if number.unsigned_abs() >= 100_000_000_000 {
            DateTime::<Utc>::from_timestamp_millis(number)
        } else {
            DateTime::<Utc>::from_timestamp_secs(number)
        };
        return date.map_or_else(
            || "—".to_owned(),
            |date| date.with_timezone(&Local).format(FORMAT).to_string(),
        );
    }
    if let Ok(date) = DateTime::parse_from_rfc3339(value) {
        return date.with_timezone(&Local).format(FORMAT).to_string();
    }
    // 旧接口没有提供偏移量时保留原有墙上时间，避免再次换算时区。
    for pattern in ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S%.f"] {
        if let Ok(date) = NaiveDateTime::parse_from_str(value, pattern) {
            return date.format(FORMAT).to_string();
        }
    }
    value.to_owned()
}

#[cfg(test)]
mod tests {
    use super::local;

    #[test]
    fn same_instant_has_one_display_value() {
        let expected = local("2024-01-01T08:00:00.2345678+08:00");
        assert_eq!(expected.len(), 19);
        assert_eq!(expected, local("1704067200"));
        assert_eq!(expected, local("1704067200234"));
        assert_eq!(local("0"), "—");
        assert_eq!(local("2024-01-01T08:00:00.23"), "2024-01-01 08:00:00");
    }
}
