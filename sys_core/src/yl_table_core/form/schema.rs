use super::{date, input, number, range, select, switch};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Serialize, Deserialize)]
pub struct Choice {
    pub label: String,
    pub value: Value,
    #[serde(default)]
    pub disabled: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Options {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    pub placeholder: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: f64,
    pub precision: Option<usize>,
    #[serde(deserialize_with = "super::select::choices")]
    pub options: Vec<Choice>,
    pub active_value: Value,
    pub inactive_value: Value,
    #[serde(alias = "allow-create")]
    pub allow_create: bool,
    pub multiple: bool,
    #[serde(alias = "max-count", alias = "maxSize", alias = "max-size")]
    pub max_count: Option<usize>,
    pub filterable: bool,
    pub clearable: bool,
    pub disabled: bool,
    #[serde(alias = "maxlength")]
    pub max_length: Option<usize>,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            unit: None,
            placeholder: String::new(),
            kind: "date".into(),
            min: None,
            max: None,
            step: 1.,
            precision: None,
            options: vec![],
            active_value: json!(true),
            inactive_value: json!(false),
            allow_create: false,
            multiple: false,
            max_count: None,
            filterable: true,
            clearable: true,
            disabled: false,
            max_length: None,
        }
    }
}

#[derive(Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    #[default]
    Input,
    InputNumber,
    Select,
    Date,
    Switch,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Edit {
    #[serde(rename = "as")]
    pub kind: Kind,
    pub options: Options,
    pub disabled: bool,
    pub required: bool,
    pub rules: Option<Vec<Rule>>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Rule {
    pub required: bool,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub len: Option<usize>,
    pub message: String,
    pub trigger: Value,
    #[serde(rename = "type")]
    pub kind: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Column {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    pub prop: String,
    pub label: String,
    pub edit_props: Option<Edit>,
    #[serde(default)]
    pub required: bool,
    pub rules: Option<Vec<Rule>>,
}

pub fn display(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(display).collect::<Vec<_>>().join(" ~ "),
        _ => v.to_string(),
    }
}

impl Column {
    pub(super) fn unit(&self) -> &str {
        self.edit_props
            .as_ref()
            .and_then(|e| e.options.unit.as_deref())
            .or(self.unit.as_deref())
            .unwrap_or("")
    }
    pub(super) fn check(&self) -> Result<(), String> {
        if self.unit().contains(['\r', '\n', '\t']) {
            return Err("显示单位必须是单行文本".into());
        }
        if self.prop.is_empty() || self.prop == "__editable" {
            return Err("无效字段名".into());
        }
        for rule in self.rules() {
            if !matches!(
                rule.kind.as_deref(),
                None | Some("string" | "number" | "integer" | "boolean" | "array" | "date")
            ) {
                return Err(format!("{} 的校验类型不支持", self.label));
            }
        }
        let Some(edit) = &self.edit_props else {
            return Ok(());
        };
        let o = &edit.options;
        if o.precision.is_some_and(|n| n > 15) || matches!((o.min,o.max),(Some(a),Some(b)) if a>b) {
            return Err("数字范围或精度无效".into());
        }
        if edit.kind == Kind::InputNumber
            && (o.step <= 0. || super::number::digits(o.step) > o.precision.unwrap_or(15))
        {
            return Err("步长必须为正数且符合小数精度".into());
        }
        if edit.kind == Kind::Date
            && !matches!(
                o.kind.strip_prefix("old-").unwrap_or(&o.kind),
                "date"
                    | "datetime"
                    | "month"
                    | "year"
                    | "daterange"
                    | "datetimerange"
                    | "monthrange"
                    | "yearrange"
            )
        {
            return Err("日期类型无效".into());
        }
        if o.multiple && edit.kind != Kind::Select {
            return Err("仅下拉选择支持 multiple".into());
        }
        if edit.kind == Kind::Select {
            select::check(o)?;
        }
        if edit.kind == Kind::Switch
            && (display(&o.active_value) == display(&o.inactive_value)
                || o.active_value.is_null()
                || o.inactive_value.is_null())
        {
            return Err("开关值无效".into());
        }
        Ok(())
    }

    pub(super) fn format(&self, v: &Value) -> String {
        if !v.is_null() {
            if let Some(e) = &self.edit_props {
                match e.kind {
                    Kind::Select if e.options.multiple => {
                        return super::multiple::label(v, &e.options)
                    }
                    Kind::Select => return select::label(v, &e.options),
                    Kind::Switch if v == &e.options.active_value => return "开".into(),
                    Kind::Switch if v == &e.options.inactive_value => return "关".into(),
                    _ => {}
                }
            }
        }
        display(v)
    }

    pub(super) fn parse(&self, text: &str) -> Result<Value, String> {
        if text.is_empty() && !self.edit_props.as_ref().is_some_and(|e| e.options.multiple) {
            return Ok(Value::Null);
        }
        let Some(e) = &self.edit_props else {
            return Ok(text.into());
        };
        let o = &e.options;
        match e.kind {
            Kind::Input => input::parse(text),
            Kind::InputNumber => number::parse(text, o),
            Kind::Select if o.multiple => super::multiple::parse(text, o),
            Kind::Select => select::parse(text, o),
            Kind::Switch => switch::parse(text, o),
            Kind::Date => {
                let kind = o.kind.strip_prefix("old-").unwrap_or(&o.kind);
                match kind.strip_suffix("range") {
                    Some(base) => range::parse(text, base),
                    None => date::parse(text, kind).map(Value::String),
                }
            }
        }
    }
}
