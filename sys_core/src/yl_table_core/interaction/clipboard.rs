//! 宿主传入原始剪贴板文本。范围检查、权限检查和最终写入必须使用同一套拆分规则。
use super::Grid;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

/// 兼容 Excel 导出的带引号字段。当前数据格仅支持单行，字段内换行和制表符各替换为一个空格。
pub(in crate::yl_table_core) fn parse(text: &str) -> Result<Vec<Vec<String>>, String> {
    let text = text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut lines = vec![];
    let mut row = vec![];
    let mut cell = String::new();
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    let mut closed = false;
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    cell.push('"')
                }
                '"' => {
                    quoted = false;
                    closed = true
                }
                '\t' | '\n' => cell.push(' '),
                _ => cell.push(c),
            }
        } else if c == '\t' || c == '\n' {
            row.push(std::mem::take(&mut cell));
            closed = false;
            if c == '\n' {
                lines.push(std::mem::take(&mut row))
            }
        } else if closed {
            return Err("引号结束后存在多余字符".into());
        } else if c == '"' && cell.is_empty() {
            quoted = true
        } else {
            cell.push(c)
        }
    }
    if quoted {
        return Err("粘贴内容中存在未闭合引号".into());
    }
    if !text.ends_with('\n') {
        row.push(cell);
        lines.push(row)
    }
    if lines.iter().any(|r| r.len() != lines[0].len()) {
        return Err("请粘贴矩形区域".into());
    }
    Ok(lines)
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl Grid {
    /// 普通网格没有表单数据源。选区清空时跳过受保护的格子，返回确实发生写入的坐标。
    pub fn clear_range(&mut self) -> Vec<u32> {
        let (top, left, bottom, right) = self.range();
        let mut out = vec![];
        for r in top..=bottom {
            for c in left..=right {
                if !self.is_taken_over(r, c)
                    && self.root_cell(r, c) == [r, c]
                    && self.edit(r, c, String::new())
                {
                    out.extend([r, c]);
                }
            }
        }
        out
    }

    pub fn check_paste(&self, text: &str) -> Result<(), String> {
        let rows = parse(text)?;
        self.check_area(rows.len(), rows[0].len())
    }
}
impl Grid {
    pub(super) fn check_area(&self, rows: usize, cols: usize) -> Result<(), String> {
        let (r, c, _, _) = self.range();
        if rows > (self.rows - r) as usize || cols > (self.cols - c) as usize {
            return Err("粘贴范围超出表格".into());
        }
        for i in r..r + rows as u32 {
            for j in c..c + cols as u32 {
                if self.is_taken_over(i, j) {
                    return Err("粘贴区域包含由 Render 接管的单元格".into());
                }
                if self.root_cell(i, j) != [i, j] {
                    return Err("不能覆盖合并区域的从属格".into());
                }
            }
        }
        Ok(())
    }
}
#[test]
fn quoted_and_protected() {
    assert_eq!(
        parse("\"a\tb\"\t\"c\"\"d\"\r\"e\r\nf\"\t2\r").unwrap(),
        [["a b", "c\"d"], ["e f", "2"]]
    );
    let mut g = Grid::new(3, 2, 100, 32).unwrap();
    g.set_render(r#"{"cells":[[1,0,{"takeover":true}]]}"#, true)
        .unwrap();
    g.select(0, 0, false);
    assert!(g.paste("a\rb").is_err());
    assert!(g.edited(0, 0).is_none());
}

/// 无业务模型时只保存稀疏修改，避免为纯滚动示例的百万格生成整表快照。
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct GridHistory {
    states: std::collections::VecDeque<(
        std::collections::BTreeMap<(u32, u32), String>,
        Vec<u32>,
        String,
    )>,
    cursor: usize,
    limit: usize,
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl GridHistory {
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen(constructor))]
    pub fn new(limit: u32) -> Self {
        Self {
            states: Default::default(),
            cursor: 0,
            limit: limit as usize,
        }
    }
    pub fn record(&mut self, g: &Grid, layout: String) {
        if self.limit == 0
            || self
                .states
                .get(self.cursor)
                .is_some_and(|s| s.0 == g.changes && s.2 == layout)
        {
            return;
        }
        self.states.truncate(self.cursor + 1);
        self.states
            .push_back((g.changes.clone(), g.selection(), layout));
        if self.states.len() > self.limit + 1 {
            self.states.pop_front();
        }
        self.cursor = self.states.len() - 1;
    }
    pub fn can_undo(&self) -> bool {
        self.cursor > 0
    }
    pub fn can_redo(&self) -> bool {
        self.cursor + 1 < self.states.len()
    }
    pub fn restore(&mut self, g: &mut Grid, redo: bool) -> Option<String> {
        if redo && !self.can_redo() || !redo && !self.can_undo() {
            return None;
        }
        self.cursor = if redo {
            self.cursor + 1
        } else {
            self.cursor - 1
        };
        let (changes, selection, layout) = &self.states[self.cursor];
        g.changes.clone_from(changes);
        Some(serde_json::json!({"layout":layout,"selection":selection}).to_string())
    }
}
