//! 固定格式标签的数字部分按两位复用，最多只需 10 个单数字和 100 个双数字。
//! 普通富文本、输入法内容和依赖上下文塑形的文字始终走完整字符串排版。
use glyphon::{Attrs, Buffer, FontSystem, Metrics, Shaping, Wrap};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Layouts {
    entries: HashMap<String, Entry>,
    generation: u64,
    pub misses: usize,
}

struct Entry {
    buffer: Buffer,
    advance: f32,
    last: u64,
}

impl Layouts {
    pub fn begin(&mut self) {
        self.misses = 0;
        self.generation += 1;
    }

    pub fn get(&self, text: &str) -> &Buffer {
        &self.entries[text].buffer
    }

    /// 使用字体提供的实际前进宽度累计位置，中间不做像素取整，保留字形的亚像素位置。
    pub fn prepare(&mut self, text: &str, size: [u32; 2], fonts: &mut FontSystem) -> f32 {
        if let Some(entry) = self.entries.get_mut(text) {
            entry.last = self.generation;
            return entry.advance;
        }
        let [_, h] = size;
        let mut buffer = Buffer::new(fonts, Metrics::new(h as f32 * 0.38, h as f32));
        // 列宽和合并宽度可变，字形按固定字号缓存，显示范围交由每次提交的裁剪矩形决定。
        buffer.set_size(None, Some(h as f32));
        buffer.set_wrap(Wrap::None);
        buffer.set_text(text, &Attrs::new(), Shaping::Advanced, None);
        buffer.shape_until_scroll(fonts, false);
        let advance = buffer.layout_runs().next().map_or(0., |run| run.line_w);
        self.entries.insert(
            text.into(),
            Entry {
                buffer,
                advance,
                last: self.generation,
            },
        );
        self.misses += 1;
        advance
    }

    pub fn trim(&mut self, cells: usize) {
        // 小分区也要容纳完整的数字组合，避免滚动时反复淘汰。只在超出容量时扫描。
        if self.entries.len() > cells * 2 + 160 {
            self.entries
                .retain(|_, entry| entry.last == self.generation);
        }
    }
}

pub(super) fn fragments(mut text: &str, numeric: bool) -> impl Iterator<Item = &str> {
    // 字体会根据前导文字选择不同的数字字形。带字母或中文前缀的数字不能
    // 单独塑形。行列编号只在中间的空格分隔处拆开，其他混排文字保持完整。
    let divider = if numeric && text.starts_with('R') {
        text.find(" · C")
    } else {
        None
    };
    let numeric = numeric && text.as_bytes().first().is_some_and(u8::is_ascii_digit);
    let mut first = divider;
    std::iter::from_fn(move || {
        if text.is_empty() {
            return None;
        }
        let n = if let Some(pos) = first.take() {
            pos
        } else if !numeric {
            text.len()
        } else if text.as_bytes()[0].is_ascii_digit() {
            text.bytes().take(2).take_while(u8::is_ascii_digit).count()
        } else {
            // ASCII 数字的字节位置必然也是 UTF-8 字符边界。
            text.find(|c: char| c.is_ascii_digit())
                .unwrap_or(text.len())
        };
        let (part, rest) = text.split_at(n);
        text = rest;
        Some(part)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numeric_boundaries() {
        assert_eq!(
            fragments("文档 00001.pdf", true).collect::<Vec<_>>(),
            ["文档 00001.pdf"]
        );
        assert_eq!(
            fragments("R1254 · C84", true).collect::<Vec<_>>(),
            ["R1254", " · C84"]
        );
        assert_eq!(fragments("输入99", false).collect::<Vec<_>>(), ["输入99"]);
    }
}
