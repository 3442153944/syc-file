//! 通用表格核心。宿主负责输入事件和呈现时机，渲染器保留最后一帧。
#[cfg(target_arch = "wasm32")]
mod bindings;
#[cfg(feature = "yl_table_demo")]
pub mod demo;
mod fonts;
pub mod form;
pub use form::FormTable;
mod interaction;
#[cfg(not(target_arch = "wasm32"))]
mod pixels;
#[cfg(not(target_arch = "wasm32"))]
pub use pixels::{PixelInput, PixelTable, PixelReadback};
#[cfg(not(target_arch = "wasm32"))]
pub use pixels::resize::{Layout as PixelLayout, Sizes as PixelSizes};
mod render;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

pub use fonts::FontLibrary;
pub use interaction::clipboard::GridHistory;
pub use interaction::{CellTag, Grid, ScrollMotion};
pub use render::schedule::{row_bands, FrameQueue};
pub use render::{Cell, Decision, Platform, TableRenderer};

/// 优先使用常规适配器。驱动未提供可用设备时尝试系统注册的软件适配器。
/// 两次尝试都失败时，宿主可以继续消费 Grid::cpu_frame 返回的图元。
pub async fn request_table_device(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface<'_>>,
) -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue), String> {
    let mut errors = vec![];
    for fallback in [false, true] {
        let adapter = match instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: surface,
                force_fallback_adapter: fallback,
                ..Default::default()
            })
            .await
        {
            Ok(v) => v,
            Err(e) => {
                errors.push(e.to_string());
                continue;
            }
        };
        match adapter.request_device(&wgpu::DeviceDescriptor {
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }).await {
            Ok((device, queue)) => return Ok((adapter, device, queue)),
            Err(e) => errors.push(e.to_string()),
        }
    }
    Err(errors.join(" / "))
}
