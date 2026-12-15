//! 数字保存为 JSON 数值。超出范围或小数位过多时拒绝写入，不静默截断。
use super::Options;
use serde_json::Value;

pub(super) fn parse(text: &str, o: &Options) -> Result<Value, String> {
    let raw = text.trim();
    let n = raw.parse::<f64>().map_err(|_| "请输入有效数字")?;
    if !n.is_finite() || n.abs() > 9_007_199_254_740_991. {
        return Err("数字超出安全范围".into());
    }
    if let Some(min) = o.min {
        if n < min {
            return Err(format!("不能小于 {min}"));
        }
    }
    if let Some(max) = o.max {
        if n > max {
            return Err(format!("不能大于 {max}"));
        }
    }
    if let Some(p) = o.precision {
        if format!("{n:.p$}").parse::<f64>().ok() != Some(n) {
            return Err(format!("最多允许 {p} 位小数"));
        }
    }
    Ok(if n.fract() == 0. {
        (n as i64).into()
    } else {
        n.into()
    })
}

pub(super) fn digits(n: f64) -> usize {
    n.to_string()
        .split_once('.')
        .map_or(0, |(_, part)| part.len())
}

/// 按输入值和步长的小数位数取整，避免连续加 0.1 得到 0.30000000000000004。
pub(super) fn step(value: &Value, up: bool, o: &Options) -> String {
    let n = value.as_f64().unwrap_or_default();
    let precision = digits(n).max(digits(o.step)).min(15);
    let next = if up { n + o.step } else { n - o.step };
    let bounded = next
        .max(o.min.unwrap_or(f64::NEG_INFINITY))
        .min(o.max.unwrap_or(f64::INFINITY));
    if bounded != next {
        return bounded.to_string();
    }
    format!("{bounded:.precision$}")
}
