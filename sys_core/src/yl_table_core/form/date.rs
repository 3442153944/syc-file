//! 日期按本地日历保存，不做 UTC 转换。紧凑输入和日历面板共用同一套校验。
pub(super) fn parse(raw: &str, kind: &str) -> Result<String, String> {
    let formatted = format_input(raw.trim(), kind);
    let raw = formatted.trim();
    let (day, time) = raw.split_once(['T', ' ']).unwrap_or((raw, ""));
    let compact = day.replace('-', "");
    let size = match kind {
        "year" => 4,
        "month" => 6,
        _ => 8,
    };
    if compact.len() != size || !compact.bytes().all(|c| c.is_ascii_digit()) {
        return Err("日期格式不正确".into());
    }
    let part = |a, b| {
        compact
            .get(a..b)
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(1)
    };
    let (y, m, d) = (part(0, 4), part(4, 6), part(6, 8));
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let days = match m {
        2 => 28 + leap as u32,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if y == 0 || !(1..=12).contains(&m) || d == 0 || d > days {
        return Err("日期不存在".into());
    }
    let mut result = format!("{y:04}-{m:02}-{d:02}");
    result.truncate(match size {
        4 => 4,
        6 => 7,
        _ => 10,
    });
    if day != compact && day != result {
        return Err("日期分隔符位置不正确".into());
    }
    if kind == "datetime" {
        let parts: Vec<_> = time.split(':').collect();
        if !(2..=3).contains(&parts.len())
            || parts.iter().enumerate().any(|(i, v)| {
                v.len() != 2
                    || !v.bytes().all(|c| c.is_ascii_digit())
                    || v.parse::<u32>().unwrap_or(99) > if i == 0 { 23 } else { 59 }
            })
        {
            return Err("请输入有效的时分秒".into());
        }
        result.push_str(&format!(
            " {}:{}:{}",
            parts[0],
            parts[1],
            parts.get(2).unwrap_or(&"00")
        ));
    } else if day != raw {
        return Err("该列只接受日期".into());
    }
    Ok(result)
}

/// 逐段补分隔符，只在下一位数字出现后补齐，避免退格时反复插入分隔符。
/// 对非法字符和多余数字保留原文，让提交校验明确报错，不能截断后当成合法日期。
pub(super) fn format_input(text: &str, ty: &str) -> String {
    let kind = ty.strip_suffix("range").unwrap_or(ty);
    let size = match kind {
        "year" => 4,
        "month" => 6,
        "datetime" => 14,
        _ => 8,
    };
    let range = ty.ends_with("range");
    if range {
        if let Some((left, right)) = text.split_once(['~', '～']) {
            // 删除第二段最后一位时也去掉连接符，保证下一次退格能继续删除第一段。
            if right.trim().is_empty() {
                return format_input(left.trim(), kind);
            }
            return format!(
                "{} ~ {}",
                format_input(left.trim(), kind),
                format_input(right.trim(), kind)
            );
        }
    }
    if !text
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '-' | '/' | '.' | ' ' | ':' | 'T'))
    {
        return text.into();
    }
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    if digits.len() > size {
        if range && digits.len() <= size * 2 {
            return format!(
                "{} ~ {}",
                format_input(&digits[..size], kind),
                format_input(&digits[size..], kind)
            );
        }
        return text.into();
    }
    let mut result = String::new();
    for (i, d) in digits.chars().enumerate() {
        match i {
            4 | 6 => result.push('-'),
            8 => result.push(' '),
            10 | 12 => result.push(':'),
            _ => {}
        }
        result.push(d);
    }
    result
}
