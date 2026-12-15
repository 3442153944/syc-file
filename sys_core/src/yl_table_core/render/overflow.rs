//! 对实际塑形结果按字形簇截行。滚动裁剪不改变排版宽度，省略号只影响绘制内容。
use super::labels::Layouts;
use glyphon::FontSystem;
impl Layouts {
    pub(super) fn fit_lines(
        &mut self,
        text: &str,
        width: f32,
        limit: usize,
        size: [u32; 2],
        fonts: &mut FontSystem,
    ) -> (Vec<String>, bool) {
        let ellipsis = self.prepare("…", size, fonts);
        let mut rest = text;
        let mut lines = Vec::new();
        for index in 0..limit {
            if rest.is_empty() {
                break;
            }
            if self.prepare(rest, size, fonts) <= width {
                lines.push(rest.to_owned());
                return (lines, false);
            }
            let last = index + 1 == limit;
            let space = if last { width - ellipsis } else { width };
            let mut end = 0;
            let mut advance = 0.;
            // 同一字形簇可以有多个字形。截断只取完整的 UTF-8 边界。
            if let Some(run) = self.get(rest).layout_runs().next() {
                for glyph in run.glyphs {
                    advance += glyph.w;
                    if advance > space {
                        break;
                    }
                    end = end.max(glyph.end);
                }
            }
            if last || end == 0 {
                if ellipsis <= width {
                    let mut line = String::from(&rest[..end]);
                    line.push('…');
                    lines.push(line);
                }
                return (lines, true);
            }
            lines.push(rest[..end].to_owned());
            rest = &rest[end..];
        }
        (lines, !rest.is_empty())
    }
}
