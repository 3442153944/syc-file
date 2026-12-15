//! 多选保留选项原始类型和用户选择顺序。单元格与剪贴板共用一套可逆的单行文本格式。
use super::{select, Options, Value};

pub(super) fn label(value: &Value, options: &Options) -> String {
    let Some(values) = value.as_array() else {
        return super::display(value);
    };
    values
        .iter()
        .map(|v| {
            select::label(v, options)
                .replace('\\', "\\\\")
                .replace('、', "\\、")
        })
        .collect::<Vec<_>>()
        .join("、")
}

pub(super) fn parse(text: &str, options: &Options) -> Result<Value, String> {
    let mut values = Vec::new();
    if !text.is_empty() {
        let mut part = String::new();
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '、' => {
                    values.push(select::parse(&part, options)?);
                    part.clear();
                }
                '\\' if matches!(chars.peek(), Some('、' | '\\')) => {
                    part.push(chars.next().unwrap())
                }
                _ => part.push(ch),
            }
        }
        values.push(select::parse(&part, options)?);
    }
    Ok(Value::Array(values))
}

pub(super) fn validate(value: &Value, options: &Options) -> Result<(), String> {
    let values = value.as_array().ok_or("多选值必须为数组")?;
    if let Some(limit) = options.max_count.filter(|&n| n > 0 && values.len() > n) {
        return Err(format!("最多选择 {limit} 项"));
    }
    for (i, v) in values.iter().enumerate() {
        if values[..i].contains(v) {
            return Err("多选项不能重复".into());
        }
        if !options.options.iter().any(|opt| &opt.value == v)
            && !(options.allow_create
                && v.as_str()
                    .is_some_and(|s| !s.trim().is_empty() && !s.contains(['\r', '\n', '\t'])))
        {
            return Err("多选值不在选项列表中".into());
        }
    }
    Ok(())
}
