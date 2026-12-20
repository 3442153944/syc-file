//! 字库归渲染核心管理。只在创建渲染器时解析字体，滚动和排版期间不访问文件或网络。
//! 原生宿主可接入已有的 fontdb 数据库，网页宿主则在 Worker 内注册外接字体。
use glyphon::{
    fontdb::{Database, Source},
    FontSystem,
};
use std::sync::Arc;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

// 只给网页和独立示例编入演示字库。桌面发行版不携带这些字节。
#[cfg(any(target_arch = "wasm32", not(feature = "desktop_system_fonts")))]
const BUILTINS: &[&str] = &["YLTableDemo", "Fira Mono"];
#[cfg(all(not(target_arch = "wasm32"), feature = "desktop_system_fonts"))]
const BUILTINS: &[&str] = &[];

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
#[derive(Clone)]
pub struct FontLibrary {
    db: Database,
    selected: String,
}

impl FontLibrary {
    /// 宿主提供字库时复用已有索引。只在首次创建桌面字库时扫描系统字体。
    pub fn from_database(mut db: Database) -> Self {
        #[cfg(all(not(target_arch = "wasm32"), feature = "desktop_system_fonts"))]
        if db.faces().next().is_none() {
            db.load_system_fonts();
        }
        #[cfg(any(target_arch = "wasm32", not(feature = "desktop_system_fonts")))]
        for bytes in [include_bytes!("YLTableDemo.ttf").as_slice(), include_bytes!("FiraMono-Medium.ttf").as_slice()] {
            db.load_font_source(Source::Binary(Arc::new(bytes)));
        }
        let mut library = Self { db, selected: String::new() };
        for family in BUILTINS.iter().copied().chain([
            "Microsoft YaHei UI", "Microsoft YaHei", "Noto Sans CJK SC", "Source Han Sans SC",
            "PingFang SC", "WenQuanYi Micro Hei", "Segoe UI", "DejaVu Sans",
        ]) {
            if library.select(family).is_ok() { break; }
        }
        library
    }

    pub fn into_system(mut self) -> FontSystem {
        if !self.selected.is_empty() { self.db.set_sans_serif_family(self.selected); }
        FontSystem::new_with_locale_and_db("zh-CN".into(), self.db)
    }

    /// 原生宿主可借用静态字体。克隆字体数据库只复制索引并共享底层字节。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn register_static(&mut self, bytes: &'static [u8]) -> Result<(), String> {
        if self.db.load_font_source(Source::Binary(Arc::new(bytes))).is_empty() {
            return Err("静态字体没有可用字族".into());
        }
        Ok(())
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
        BUILTINS.iter().map(|name| (*name).to_owned()).collect()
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
        let name = if name.is_empty() {
            let Some(&default) = BUILTINS.first() else { return Ok(()) };
            default
        } else { name };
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
            assert_eq!(face(4), "YLTableDemo");
        }
    }
}
