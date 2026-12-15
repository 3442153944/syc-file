//! 按数据行校验，不依赖视口内是否挂载了编辑器。自定义规则覆盖自动必填规则。
use super::{display, Column, FormTable, Kind, Rule};
use serde_json::{json, Value};

impl Column {
    pub(super) fn rules(&self) -> &[Rule] {
        self.rules
            .as_deref()
            .or_else(|| self.edit_props.as_ref()?.rules.as_deref())
            .unwrap_or_default()
    }
    pub(super) fn validate(&self, v: &Value) -> Result<(), String> {
        let empty = v.is_null()
            || v.as_str().is_some_and(|s| s.trim().is_empty())
            || v.as_array().is_some_and(Vec::is_empty);
        let e = self.edit_props.as_ref();
        if e.is_some_and(|e| e.options.multiple) && !v.is_null() && !v.is_array() {
            return Err("多选值必须为数组".into());
        }
        let auto = self.rules.is_none() && e.and_then(|e| e.rules.as_ref()).is_none();
        if empty && auto && (self.required || e.is_some_and(|p| p.required)) {
            return Err(format!("{}为必填项", self.label));
        }
        if !empty {
            // 已禁用的选项允许保留历史值，用户重新选择时由控件解析器拒绝。
            let known = e.is_some_and(|e| {
                e.kind == Kind::Select
                    && !e.options.multiple
                    && e.options.options.iter().any(|c| c.value == *v)
            });
            if let Some(e) = e {
                match e.kind {
                    Kind::Select if e.options.multiple => super::multiple::validate(v, &e.options)?,
                    Kind::Input
                        if e.options.max_length.is_some_and(|limit| {
                            v.as_str().is_some_and(|s| s.chars().count() > limit)
                        }) =>
                    {
                        return Err(format!(
                            "{}最多输入 {} 个字符",
                            self.label,
                            e.options.max_length.unwrap()
                        ))
                    }
                    Kind::Select if known => {}
                    Kind::Select if !e.options.allow_create || !v.is_string() => {
                        return Err("不在选项列表中".into())
                    }
                    Kind::Switch
                        if v != &e.options.active_value && v != &e.options.inactive_value =>
                    {
                        return Err("开关值无效".into())
                    }
                    Kind::InputNumber if !v.is_number() => return Err("请输入数字".into()),
                    Kind::Input if !v.is_string() => return Err("请输入文本".into()),
                    _ => {
                        self.parse(&display(v))?;
                    }
                }
            }
        }
        for rule in self.rules() {
            if empty && !rule.required {
                continue;
            }
            let size = v.as_f64().unwrap_or_else(|| {
                v.as_array()
                    .map(Vec::len)
                    .unwrap_or_else(|| display(v).chars().count()) as f64
            });
            let valid_type = match rule.kind.as_deref() {
                Some("integer") => v.as_f64().is_some_and(|n| n.fract() == 0.),
                Some("number") => v.is_number(),
                Some("string") => v.is_string(),
                Some("boolean") => v.is_boolean(),
                Some("array") => v.is_array(),
                Some("date") => {
                    e.is_some_and(|e| e.kind == Kind::Date)
                        || super::date::parse(&display(v), "date").is_ok()
                }
                _ => true,
            };
            if empty
                || !valid_type
                || rule.min.is_some_and(|n| size < n)
                || rule.max.is_some_and(|n| size > n)
                || rule.len.is_some_and(|n| size != n as f64)
            {
                return Err(if rule.message.is_empty() {
                    format!("{}不符合校验规则", self.label)
                } else {
                    rule.message.clone()
                });
            }
        }
        Ok(())
    }
}

impl FormTable {
    pub(super) fn errors(&self, only: Option<u32>) -> Vec<Value> {
        let mut errors = Vec::new();
        for (i, row) in self
            .rows
            .iter()
            .enumerate()
            .skip(only.unwrap_or_default() as usize)
            .take(if only.is_some() { 1 } else { self.rows.len() })
        {
            if row["__editable"] != true {
                continue;
            }
            for (col, c) in self.columns.iter().enumerate() {
                if let Err(message) = c.validate(c.read(row)) {
                    errors.push(json!({"index":i,"col":col,"prop":c.prop,"label":c.label,"message":message}));
                }
            }
        }
        errors
    }
}
