//! 业务页可携带异步返回的缩略图。图集按实际出现的文件类型压紧，滚动只共享行号映射。
use resvg::{tiny_skia, usvg};
use slint::{Model, ModelRc, SharedString};
use std::sync::{Arc, OnceLock, Weak};
use sys_core::yl_table_core::PixelTable;

pub(crate) const ICON_EDGE: u32 = 48;
const TILE_BYTES: usize = (ICON_EDGE * ICON_EDGE * 4) as usize;
const MAX_LAYERS: usize = 64;

macro_rules! icon {
    ($kind:literal, $file:literal, $colors:expr) => {
        (
            $kind,
            include_bytes!(concat!("../../ui/assets/fa/", $file, ".svg")),
            $colors,
        )
    };
}

// 从 Web 的 FileTypeIcon 复用图形和分类配色，依次为浅色、深色。
const ICONS: &[(&str, &[u8], [u32; 2])] = &[
    icon!("folder", "Folder", [0xac6300, 0xe6b75c]),
    icon!("image", "FileImage", [0x168568, 0x43ba98]),
    icon!("video", "FileVideo", [0x7c3aed, 0xb194ff]),
    icon!("audio", "FileAudio", [0xac6300, 0xe6b75c]),
    icon!("pdf", "FilePdf", [0xc43d4b, 0xf0808a]),
    icon!("word", "FileWord", [0x2f6feb, 0x83afff]),
    icon!("excel", "FileExcel", [0x168568, 0x43ba98]),
    icon!("csv", "FileCsv", [0x0f766e, 0x52cabf]),
    icon!("powerpoint", "FilePowerpoint", [0xe8792b, 0xffa66b]),
    icon!("archive", "FileArchive", [0xc08a2e, 0xefbc62]),
    icon!("code", "FileCode", [0x2080a0, 0x63c2e1]),
    icon!("text", "FileAlt", [0x64748b, 0x94a3b8]),
    icon!("windows-app", "Windows", [0x0078d4, 0x64bcff]),
    icon!("executable", "WindowMaximize", [0x2f6feb, 0x83afff]),
    icon!("signature", "FileSignature", [0xc43d4b, 0xf0808a]),
    icon!("font", "Font", [0x7c3aed, 0xb194ff]),
    icon!("database", "Database", [0x0f766e, 0x52cabf]),
    icon!("model", "Cube", [0x8b5cf6, 0xbe9bff]),
    icon!("file", "File", [0x64748b, 0x94a3b8]),
];

pub(super) fn id(kind: &str) -> u32 {
    if kind.is_empty() {
        return 0;
    }
    ICONS
        .iter()
        .position(|v| v.0 == kind)
        .map_or(ICONS.len(), |i| i + 1) as u32
}

fn atlas(dark: bool) -> (u32, Vec<u8>) {
    const EDGE: u32 = ICON_EDGE;
    let mut bytes = Vec::with_capacity(ICONS.len() * (EDGE * EDGE * 4) as usize);
    for &(_, svg, colors) in ICONS {
        let mut tile = tiny_skia::Pixmap::new(EDGE, EDGE).unwrap();
        if let Ok(tree) = usvg::Tree::from_data(svg, &usvg::Options::default()) {
            let size = tree.size();
            let side = EDGE as f32;
            let scale = side / size.width().max(size.height());
            let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(
                (side - size.width() * scale) / 2.,
                (side - size.height() * scale) / 2.,
            );
            resvg::render(&tree, transform, &mut tile.as_mut());
        }
        let [_, r, g, b] = colors[dark as usize].to_be_bytes();
        for pixel in tile.pixels() {
            bytes.extend_from_slice(&[r, g, b, pixel.alpha()]);
        }
    }
    (EDGE, bytes)
}

// Slint 仍只看见文件类型字符串。像素由不可变模型持有，不经过字符串编码或全局缓存。
struct FileIcons {
    kinds: Vec<SharedString>,
    thumbnails: Vec<(usize, Arc<[u8]>)>,
}

impl Model for FileIcons {
    type Data = SharedString;

    fn row_count(&self) -> usize {
        self.kinds.len()
    }

    fn row_data(&self, index: usize) -> Option<Self::Data> {
        self.kinds.get(index).cloned()
    }

    fn model_tracker(&self) -> &dyn slint::ModelTracker {
        &()
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// 行号从 0 开始，像素为 ICON_EDGE 见方的非预乘 RGBA。更新时整体替换当页快照。
pub(crate) fn file_icons(
    kinds: Vec<SharedString>,
    thumbnails: Vec<(usize, Arc<[u8]>)>,
) -> ModelRc<SharedString> {
    ModelRc::new(FileIcons { kinds, thumbnails })
}

enum Tile {
    Svg(usize),
    Photo(Arc<[u8]>),
}

#[derive(Clone, Default)]
pub(super) struct Page {
    pub ids: Arc<[u32]>,
    tiles: Arc<[Tile]>,
}

impl Page {
    pub fn from_model(model: &ModelRc<SharedString>) -> Self {
        let mut layers = [0; ICONS.len() + 1];
        let mut tiles = Vec::new();
        // 先保留本页所有分类的回退图标，超过图集上限的缩略图仍显示正确的类别。
        let mut ids: Vec<_> = model.iter().map(|kind| {
            let kind = id(kind.as_str()) as usize;
            if kind != 0 && layers[kind] == 0 {
                tiles.push(Tile::Svg(kind - 1));
                layers[kind] = tiles.len() as u32;
            }
            layers[kind]
        }).collect();
        if let Some(files) = model.as_any().downcast_ref::<FileIcons>() {
            let media = ["image", "video", "audio"].map(|name| layers[id(name) as usize]);
            for (row, pixels) in &files.thumbnails {
                if tiles.len() >= MAX_LAYERS {
                    break;
                }
                let Some(layer) = ids.get_mut(*row) else { continue };
                if *layer != 0 && media.contains(layer) && pixels.len() == TILE_BYTES {
                    tiles.push(Tile::Photo(pixels.clone()));
                    *layer = tiles.len() as u32;
                }
            }
        }
        Self { ids: ids.into(), tiles: tiles.into() }
    }

    fn rgba(&self, dark: bool) -> Vec<u8> {
        // 仅内置 SVG 可跨页面、跨账号复用，缩略图随本页快照释放。
        static BASE: [OnceLock<Vec<u8>>; 2] = [OnceLock::new(), OnceLock::new()];
        let base = BASE[dark as usize].get_or_init(|| atlas(dark).1);
        let mut pixels = Vec::with_capacity(self.tiles.len() * TILE_BYTES);
        for tile in self.tiles.iter() {
            match tile {
                Tile::Svg(i) => pixels.extend_from_slice(&base[i * TILE_BYTES..(i + 1) * TILE_BYTES]),
                Tile::Photo(bytes) => pixels.extend_from_slice(bytes),
            }
        }
        pixels
    }
}

#[derive(Default)]
pub(super) struct Atlas {
    bound: Option<(bool, Weak<[Tile]>)>,
}

impl Atlas {
    pub fn bind(&mut self, table: &mut PixelTable, page: &Page, dark: bool) -> Result<(), String> {
        if page.tiles.is_empty() {
            return Ok(());
        }
        let key = Arc::downgrade(&page.tiles);
        if self.bound.as_ref().is_some_and(|(theme, old)| *theme == dark && old.ptr_eq(&key)) {
            return Ok(());
        }
        table.set_icons(ICON_EDGE, page.rgba(dark))?;
        self.bound = Some((dark, key));
        Ok(())
    }
}

#[test]
fn full_photo_page_preserves_each_thumbnail() {
    let kinds = vec![SharedString::from("image"); 50];
    let photos = (0..50).map(|i| (i, Arc::from(vec![i as u8; TILE_BYTES]))).collect();
    let page = Page::from_model(&file_icons(kinds, photos));
    assert!(page.tiles.len() <= MAX_LAYERS);
    for dark in [false, true] {
        let rgba = page.rgba(dark);
        for (i, &layer) in page.ids.iter().enumerate() {
            assert_eq!(rgba[(layer as usize - 1) * TILE_BYTES], i as u8);
        }
    }
}

#[test]
fn invalid_photo_does_not_replace_folder_or_other_rows() {
    let kinds = ["folder", "image", "image", "windows-app"].map(SharedString::from);
    let tile: Arc<[u8]> = vec![255; TILE_BYTES].into();
    let photos = vec![(0, tile.clone()), (1, vec![1; 3].into()), (2, tile.clone()), (4, tile)];
    let page = Page::from_model(&file_icons(kinds.to_vec(), photos));
    assert_eq!(&*page.ids, &[1, 2, 4, 3]);
}

#[test]
fn file_atlas_has_no_empty_layers() {
    let (edge, bytes) = atlas(false);
    for tile in bytes.chunks_exact((edge * edge * 4) as usize) {
        assert!(tile.chunks_exact(4).any(|p| p[3] != 0));
    }
}
