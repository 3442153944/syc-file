//! 日期范围使用两个单独的日期值，展示和剪贴板以波浪号连接。
use super::date;
use serde_json::{json, Value};

pub(super) fn parse(text: &str, kind: &str) -> Result<Value, String> {
    let formatted = date::format_input(text, &format!("{kind}range"));
    let text = formatted.as_str();
    let (from, to) = text.split_once(['~', '～']).ok_or("请填写起止日期")?;
    let start = date::parse(from, kind)?;
    let end = date::parse(to, kind)?;
    if start > end {
        return Err("结束日期不能早于开始日期".into());
    }
    Ok(json!([start, end]))
}
