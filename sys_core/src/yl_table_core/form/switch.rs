//! 开关可绑定布尔、数字或字符串，关闭状态不能被当作未填写。
use super::{display, Options};
use serde_json::Value;

pub(super) fn parse(text: &str, o: &Options) -> Result<Value, String> {
    if text == display(&o.active_value) {
        return Ok(o.active_value.clone());
    }
    if text == display(&o.inactive_value) {
        return Ok(o.inactive_value.clone());
    }
    match text {
        "开" | "true" | "1" => Ok(o.active_value.clone()),
        "关" | "false" | "0" => Ok(o.inactive_value.clone()),
        _ => Err("请输入开或关".into()),
    }
}
