//! 应用内图标使用和窗口相同的品牌资源。尺寸变化时才重新采样。
use crate::{AppWindow, Branding};
use image::imageops::{FilterType, resize};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use std::cell::RefCell;
use std::collections::VecDeque;

/// Windows 通过同一应用标识关联开始菜单、任务栏和运行中的窗口。必须在创建窗口之前设置。
#[cfg(windows)]
pub fn register_app_id() {
    use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    let id: Vec<u16> = include_str!("../../installer/app-id.txt").trim().encode_utf16().chain([0]).collect();
    let hr = unsafe { SetCurrentProcessExplicitAppUserModelID(id.as_ptr()) };
    if hr < 0 {
        crate::diagnostics::record("WARN", "窗口", format!("设置应用标识失败，HRESULT={hr:#010x}"));
    }
}

fn original_logo() -> image::RgbaImage {
    let mut original = image::load_from_memory(include_bytes!("../../ui/assets/cloud.png"))
        .expect("内置应用图标损坏")
        .into_rgba8();
    // 先预乘透明度，避免完全透明的背景色混入云朵边缘。
    for pixel in original.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel.0[..3] {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
    original
}

fn scaled_logo(original: &image::RgbaImage, edge: u32) -> image::RgbaImage {
    let mut scaled = resize(original, edge, edge, FilterType::Lanczos3);
    // Lanczos 的负权重可能使边缘颜色超过透明度。Slint 的预乘混色要求
    // 每个颜色通道都不大于 alpha，否则与浅色背景相加时会溢出。
    for pixel in scaled.pixels_mut() {
        let alpha = pixel[3];
        for channel in &mut pixel.0[..3] {
            *channel = (*channel).min(alpha);
        }
    }
    scaled
}

pub fn install(ui: &AppWindow) {
    let original = original_logo();
    // 导航栏与关于窗口反复挂载时复用已采样的图标，连续缩放只保留近期尺寸。
    let cache = RefCell::new(VecDeque::<(u32, Image)>::new());
    ui.global::<Branding>().on_logo(move |size| {
        let edge = size.clamp(1, 512) as u32;
        if let Some((_, image)) = cache.borrow().iter().find(|(size, _)| *size == edge) {
            return image.clone();
        }
        let scaled = scaled_logo(&original, edge);
        let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
            scaled.as_raw(),
            edge,
            edge,
        );
        let image = Image::from_rgba8_premultiplied(buffer);
        let mut recent = cache.borrow_mut();
        recent.push_front((edge, image.clone()));
        recent.truncate(4);
        image
    });
}

#[test]
fn logo_pixels_are_premultiplied_at_common_scales() {
    let original = original_logo();
    for edge in [50, 56, 62, 63, 75, 88, 100, 125, 150] {
        let scaled = scaled_logo(&original, edge);
        assert!(scaled.pixels().all(|p| p.0[..3].iter().all(|&c| c <= p[3])), "{edge}");
    }
}
