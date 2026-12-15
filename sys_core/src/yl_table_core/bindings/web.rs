//! 独立网页和业务前端共用的最小接口。浏览器拥有 Canvas，Rust 持有 GPU 纹理。
//! 网页只负责传递单元格变化和唤醒时间，不在 JS 中重复绘制文字或背景。
use super::super::{Cell, Decision, Platform, TableRenderer};
use std::{num::NonZeroU32, time::Duration};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct WebTable {
    pub(in crate::yl_table_core) renderer: TableRenderer,
    instance: wgpu::Instance,
    surfaces: Vec<wgpu::Surface<'static>>,
    config: wgpu::SurfaceConfiguration,
    device: wgpu::Device,
    queue: wgpu::Queue,
    blitter: wgpu::util::TextureBlitter,
}

#[wasm_bindgen]
impl WebTable {
    pub fn set_render_images(
        &mut self,
        side: u32,
        bytes: &[u8],
        ratios: &[f32],
    ) -> Result<(), String> {
        self.renderer.set_render_images(side, bytes, ratios)
    }
    pub fn overflow_cells(&self) -> Vec<u32> {
        self.renderer.overflow_cells()
    }

    /// 手机与桌面浏览器使用相同的 wasm32 目标，平台策略必须由宿主传入。
    /// 使用已选好字族的核心字库，渲染器接管其生命周期，后续帧不再传输字体。
    pub async fn create(
        canvas: JsValue,
        mobile: bool,
        library: super::super::FontLibrary,
        columns: u32,
        rows: u32,
        cell_width: Option<u32>,
        cell_height: Option<u32>,
    ) -> Result<WebTable, JsValue> {
        // Worker 没有 DOM。使用同一套渲染器，按传入的目标选择离屏或页面画布。
        let (width, height, target) = if let Some(c) = canvas.dyn_ref::<web_sys::OffscreenCanvas>()
        {
            (
                c.width(),
                c.height(),
                wgpu::SurfaceTarget::OffscreenCanvas(c.clone()),
            )
        } else {
            let c = canvas
                .dyn_into::<web_sys::HtmlCanvasElement>()
                .map_err(|_| "不支持的画布类型")?;
            (c.width(), c.height(), wgpu::SurfaceTarget::Canvas(c))
        };
        if columns == 0 || rows == 0 || width == 0 || height == 0 {
            return Err("表格与画布尺寸不能为空".into());
        }
        let fonts = library.into_system();
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(target).map_err(|e| e.to_string())?;
        let (adapter, device, queue) =
            super::super::request_table_device(&instance, Some(&surface)).await?;
        let mut config = surface
            .get_default_config(&adapter, width, height)
            .ok_or("画布格式不受支持")?;
        // 背景与字形使用相同的非 sRGB 字节表示，合成时避免额外的伽马变换。
        if let Some(format) = surface
            .get_capabilities(&adapter)
            .formats
            .iter()
            .find(|f| !f.is_srgb())
        {
            config.format = *format;
        }
        let platform = if mobile {
            Platform::Mobile
        } else {
            Platform::Desktop
        };
        let renderer = TableRenderer::new(
            device.clone(),
            queue.clone(),
            fonts,
            platform,
            [width, height],
            [
                cell_width.unwrap_or_else(|| width.div_ceil(columns)),
                cell_height.unwrap_or_else(|| height.div_ceil(rows)),
            ],
        )?;
        surface.configure(&device, &config);
        let blitter = wgpu::util::TextureBlitter::new(&device, config.format);
        Ok(Self {
            renderer,
            instance,
            surfaces: vec![surface],
            config,
            device,
            queue,
            blitter,
        })
    }

    /// 0 恢复平台默认上限，移动端的手动设置也不会突破 120 FPS。
    pub fn set_max_fps(&mut self, fps: u32) -> u32 {
        self.renderer.set_max_fps(NonZeroU32::new(fps));
        self.renderer.max_fps().unwrap_or(0)
    }

    pub fn set_cell(&mut self, row: u32, col: u32, text: String, rgb: u32) -> bool {
        self.renderer.set_cell(
            row,
            col,
            Cell {
                text,
                background: [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8],
            },
        )
    }

    /// 返回值为毫秒。无内容变化时仅需每秒检查一次，数据变化可以提前唤醒。
    pub fn delay_ms(&self, now_ms: f64) -> f64 {
        match self.renderer.poll(timestamp(now_ms)) {
            Decision::Wait(delay) => delay.as_secs_f64() * 1000.,
            Decision::Reuse => 1000.,
            Decision::Redraw => 0.,
        }
    }

    /// 正数表示本帧重绘的单元格数，0 表示保留画面，-1 表示需要稍后再试。
    pub fn tick(&mut self, now_ms: f64) -> Result<i32, JsValue> {
        let now = timestamp(now_ms);
        match self.renderer.poll(now) {
            Decision::Wait(_) => return Ok(-1),
            Decision::Reuse => return Ok(0),
            Decision::Redraw => {}
        }
        self.snapshot(now_ms)
    }

    /// 直接呈现时同一分区的输出画布共用设备、文字图集和持久纹理。
    /// 正在显示的画布、已经就绪的画布和正在写入的画布互不覆盖。
    pub fn add_output(&mut self, canvas: web_sys::OffscreenCanvas) -> Result<(), JsValue> {
        if canvas.width() != self.config.width
            || canvas.height() != self.config.height
            || self.surfaces.len() >= 3
        {
            return Err("输出画布尺寸不一致或超出三个输出槽位".into());
        }
        let surface = self
            .instance
            .create_surface(wgpu::SurfaceTarget::OffscreenCanvas(canvas))
            .map_err(|e| e.to_string())?;
        surface.configure(&self.device, &self.config);
        self.surfaces.push(surface);
        Ok(())
    }

    /// 离屏画布交出 ImageBitmap 后已不保留内容。即使单元格值没有变化，
    /// 也要把持久纹理合成到新的画布纹理，保证接收端总能得到完整快照。
    pub fn snapshot(&mut self, now_ms: f64) -> Result<i32, JsValue> {
        self.present_to(0, now_ms)
    }

    pub fn present_to(&mut self, index: usize, now_ms: f64) -> Result<i32, JsValue> {
        let surface = self.surfaces.get(index).ok_or("不存在的输出画布")?;
        let now = timestamp(now_ms);
        if self.renderer.pending_cells() > 0 && matches!(self.renderer.poll(now), Decision::Wait(_))
        {
            return Ok(-1);
        }
        // 先取得交换链纹理。若获取失败，保留脏区，允许宿主稍后重试。
        use wgpu::CurrentSurfaceTexture as Frame;
        let (frame, reconfigure) = match surface.get_current_texture() {
            Frame::Success(frame) => (frame, false),
            Frame::Suboptimal(frame) => (frame, true),
            Frame::Timeout | Frame::Occluded => return Ok(-1),
            Frame::Outdated => {
                surface.configure(&self.device, &self.config);
                return Ok(-1);
            }
            Frame::Lost => return Err("画布已失效，请重新创建表格".into()),
            Frame::Validation => return Err("获取 WebGPU 画布纹理时校验失败".into()),
        };
        let count = self.renderer.pending_cells();
        self.renderer.render(now)?;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.blitter.copy(
            &self.device,
            &mut encoder,
            self.renderer.view(),
            &frame.texture.create_view(&Default::default()),
        );
        self.queue.submit([encoder.finish()]);
        self.queue.present(frame);
        // 旧帧仍可显示时先提交它，等交换链释放该纹理后再重新配置。
        if reconfigure {
            surface.configure(&self.device, &self.config);
        }
        Ok(count as i32)
    }
}

fn timestamp(ms: f64) -> Duration {
    Duration::try_from_secs_f64(ms / 1000.).unwrap_or_default()
}

/// 先在宿主检查展示预算，再决定是否安排后台内容生成。后台不再按同一上限二次限帧。
#[wasm_bindgen]
pub struct PresentationClock(super::super::render::FrameClock);

#[wasm_bindgen]
impl PresentationClock {
    #[wasm_bindgen(constructor)]
    pub fn new(mobile: bool) -> Self {
        Self(super::super::render::FrameClock::new(if mobile {
            Platform::Mobile
        } else {
            Platform::Desktop
        }))
    }
    pub fn set_max_fps(&mut self, fps: u32) -> u32 {
        self.0.set_max_fps(NonZeroU32::new(fps));
        self.0.max_fps().unwrap_or(0)
    }
    pub fn note_input(&mut self, now_ms: f64) {
        self.0.note_input(timestamp(now_ms));
    }
    pub fn keep_sampling(&self, now_ms: f64) -> bool {
        self.0.keep_sampling(timestamp(now_ms))
    }
    pub fn delay_ms(&mut self, now_ms: f64) -> f64 {
        self.0.invalidate();
        match self.0.poll(timestamp(now_ms)) {
            Decision::Wait(d) => d.as_secs_f64() * 1000.,
            _ => 0.,
        }
    }
    pub fn submitted(&mut self, now_ms: f64) {
        self.0.submitted(timestamp(now_ms));
    }
}
