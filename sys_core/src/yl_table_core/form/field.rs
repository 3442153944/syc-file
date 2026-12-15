//! 点分字段统一在此读写。先检查所有父路径，避免矩形粘贴途中发现类型冲突导致部分写入。
use super::{Column, Value};

impl Column {
    pub(super) fn read<'a>(&self, row: &'a Value) -> &'a Value {
        if let Some(value) = row.get(&self.prop) {
            return value;
        }
        self.prop.split('.').fold(row, |node, key| &node[key])
    }

    pub(super) fn write(&self, row: &mut Value, value: Value) {
        // 构造时已拒绝父子列同时出现，字段写入不会破坏另一列的父对象。
        // 兼容已有数据直接把带点的完整名称用作键的情况，避免编辑后生成第二份值。
        if row.get(&self.prop).is_some() {
            row[&self.prop] = value;
            return;
        }
        let mut target = row;
        for key in self.prop.split('.') {
            target = &mut target[key];
        }
        *target = value;
    }

    pub(super) fn check_path(&self, rows: &[Value]) -> Result<(), String> {
        if self.prop.split('.').any(str::is_empty) || self.prop.starts_with("__editable.") {
            return Err(format!("字段路径无效 {}", self.prop));
        }
        if !self.prop.contains('.') {
            return Ok(());
        }
        for (index, row) in rows.iter().enumerate() {
            if row.get(&self.prop).is_some() {
                continue;
            }
            let mut parent = row;
            for key in self.prop.split('.') {
                if !parent.is_null() && !parent.is_object() {
                    return Err(format!(
                        "第 {} 行 {} 的父字段不是对象",
                        index + 1,
                        self.prop
                    ));
                }
                parent = &parent[key];
            }
        }
        Ok(())
    }

    pub(super) fn required_mark(&self) -> bool {
        self.required
            || self.edit_props.as_ref().is_some_and(|e| e.required)
            || self.rules().iter().any(|r| r.required)
    }
}
