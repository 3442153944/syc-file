//! 下拉选项分离真实值与展示名。构造时拦截歧义，避免复制后粘贴到另一个选项。
use super::{display, Options};
use serde_json::Value;

pub(super) fn parse(text: &str, o: &Options) -> Result<Value, String> {
    if text.trim().is_empty() {
        return Err("选项不能为空".into());
    }
    let mut items = o
        .options
        .iter()
        .filter(|v| v.label == text || display(&v.value) == text);
    let Some(item) = items.next() else {
        if o.allow_create {
            return Ok(text.into());
        }
        return Err("不在选项列表中".into());
    };
    if items.next().is_some() {
        return Err("选项名称或值不唯一".into());
    }
    if item.disabled {
        return Err("该选项已禁用".into());
    }
    Ok(item.value.clone())
}

pub(super) fn label(v: &Value, o: &Options) -> String {
    o.options
        .iter()
        .find(|item| item.value == *v)
        .map(|item| item.label.clone())
        .unwrap_or_else(|| display(v))
}

/// 兼容 MtTable 的字符串、数字简写和完整选项对象。统一后仍保留原始数值类型。
pub(super) fn choices<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<Vec<super::Choice>, D::Error> {
    use serde::Deserialize;
    Vec::<Value>::deserialize(de)?
        .into_iter()
        .map(|v| {
            if v.is_string() || v.is_number() {
                Ok(super::Choice {
                    label: display(&v),
                    value: v,
                    disabled: false,
                })
            } else {
                serde_json::from_value(v).map_err(serde::de::Error::custom)
            }
        })
        .collect()
}

pub(super) fn check(o: &Options) -> Result<(), String> {
    let mut keys = std::collections::BTreeMap::new();
    for (i, c) in o.options.iter().enumerate() {
        if c.value.is_object() || c.value.is_array() || c.value.is_null() {
            return Err("选项值必须是字符串、数字或布尔值".into());
        }
        for key in [c.label.clone(), display(&c.value)] {
            if key.trim().is_empty()
                || key.contains(['\n', '\r', '\t'])
                || keys.insert(key, i).is_some_and(|old| old != i)
            {
                return Err("选项值或标签为空、含换行或存在歧义".into());
            }
        }
    }
    Ok(())
}
