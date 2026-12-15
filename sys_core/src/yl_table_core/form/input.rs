//! 文本保留原始空格，必填校验另外判断纯空白，避免编辑时悄悄改变用户数据。
use serde_json::Value;

pub(super) fn parse(text: &str) -> Result<Value, String> {
    if text.contains(['\r', '\n', '\t']) {
        return Err("单行文本不能包含换行或制表符".into());
    }
    Ok(text.into())
}
