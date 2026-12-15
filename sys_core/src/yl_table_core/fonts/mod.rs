//! 字库归渲染核心管理。只在创建渲染器时解析字体，滚动和排版期间不访问文件或网络。
//! 原生宿主可接入已有的 fontdb 数据库，网页宿主则在 Worker 内注册外接字体。
use glyphon::{
    fontdb::{Database, Source},
    FontSystem,
};
use std::sync::Arc;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

const DEFAULT: &str = "YLTableDemo";
const MONO: &str = "Fira Mono";
const CHINESE: &[u8] = include_bytes!("YLTableDemo.ttf");
const LATIN: &[u8] = include_bytes!("FiraMono-Medium.ttf");

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct FontLibrary {
    db: Database,
    selected: String,
}

impl FontLibrary {
    /// 系统字库或宿主字体服务可直接交出数据库。已有字体优先，内置中文用于缺字回退。
    pub fn from_database(mut db: Database) -> Self {
        for bytes in [CHINESE, LATIN] {
            // 借用编译进模块的静态数据，避免在每个绘制分区再复制一份完整字体。
            db.load_font_source(Source::Binary(Arc::new(bytes)));
        }
        Self {
            db,
            selected: DEFAULT.into(),
        }
    }

    pub fn into_system(mut self) -> FontSystem {
        self.db.set_sans_serif_family(self.selected);
        FontSystem::new_with_locale_and_db("zh-CN".into(), self.db)
    }
}

impl Default for FontLibrary {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl FontLibrary {
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen(constructor))]
    pub fn new() -> Self {
        Self::from_database(Database::new())
    }

    /// 查询内置名称不需要构建字体数据库，页面可以直接生成选择器。
    pub fn builtins() -> Vec<String> {
        vec![DEFAULT.into(), MONO.into()]
    }

    /// 加载经过宿主授权的字体数据。集合文件可能包含多个字族，返回所有可选名称。
    pub fn register(&mut self, bytes: Vec<u8>) -> Result<Vec<String>, String> {
        let ids = self.db.load_font_source(Source::Binary(Arc::new(bytes)));
        let mut names = Vec::new();
        for id in ids {
            if let Some(face) = self.db.face(id) {
                for (name, _) in &face.families {
                    if !names.contains(name) {
                        names.push(name.clone())
                    }
                }
            }
        }
        if names.is_empty() {
            return Err("字库中没有可用的字体，请检查 TTF、OTF 或 TTC 数据".into());
        }
        Ok(names)
    }

    /// 按字体内部的字族名称匹配，拒绝不存在的名称，避免误以为已切换成功。
    pub fn select(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        let name = if name.is_empty() { DEFAULT } else { name };
        let family = self
            .db
            .faces()
            .flat_map(|f| f.families.iter())
            .find(|(family, _)| family.eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("未接入字体：{name}"))?;
        self.selected = family.0.clone();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphon::{Attrs, Buffer, Metrics, Shaping};
    #[test]
    fn embedded_fonts_and_fallback() {
        for name in FontLibrary::builtins() {
            let mut library = FontLibrary::new();
            assert!(library.select("missing").is_err());
            assert!(library.register(vec![1, 2, 3]).is_err());
            library.select(&name).unwrap();
            let mut fonts = library.into_system();
            let mut buffer = Buffer::new(&mut fonts, Metrics::new(16., 32.));
            buffer.set_text("ABC中文", &Attrs::new(), Shaping::Advanced, None);
            buffer.shape_until_scroll(&mut fonts, false);
            let run = buffer.layout_runs().next().unwrap();
            assert_eq!(run.glyphs.len(), 5);
            assert!(run.glyphs.iter().all(|g| g.glyph_id != 0));
            let face = |i: usize| &fonts.db().face(run.glyphs[i].font_id).unwrap().families[0].0;
            assert_eq!(face(0), &name);
            assert_eq!(face(4), DEFAULT);
        }
    }
}
