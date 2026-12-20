mod arrows;
mod images;
mod labels;
use super::interaction::Decoration;
mod overflow;
use super::interaction::Skin;
use std::borrow::Cow;
mod pacing;
pub mod schedule;
use glyphon::{
    Cache, Color, FontSystem, Resolution, SwashCache, TextArea, TextAtlas, TextBounds,
    TextRenderer, Viewport,
};
pub(super) use pacing::FrameClock;
pub use pacing::{Decision, Platform};
use std::{collections::BTreeMap, num::NonZeroU32, time::Duration};

/// 坐标使用视口内的行列索引。原生宿主与网页宿主都只需提交可见单元格。
#[derive(Clone, PartialEq, Eq)]
pub struct Cell {
    pub text: String,
    /// 不透明背景色。覆盖旧背景后再写新字形，短文本不会残留上次的尾部。
    pub background: [u8; 3],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Rect {
    bounds: [f32; 4],
    color: [u8; 4],
    control: [f32; 4],
    clip: [f32; 4],
    shape: [f32; 4],
    mark: [u8; 4],
    line: [u8; 4],
    arrows: [f32; 2],
    outer: [f32; 2],
    center: [f32; 2],
    end: [u8; 4],
    uv: [f32; 4],
    params: [f32; 4],
    tag: [u8; 4],
    badge: [f32; 4],
    picture: [f32; 4],
}

/// 持久纹理中的单元格矩形、裁剪和排版统一使用物理像素。
pub struct TableRenderer {
    clock: FrameClock,
    device: wgpu::Device,
    queue: wgpu::Queue,
    view: wgpu::TextureView,
    clear: wgpu::Color,
    pipeline: wgpu::RenderPipeline,
    arrows: arrows::Arrows,
    images: wgpu::BindGroup,
    ratios: Vec<f32>,
    instances: Option<wgpu::Buffer>,
    fonts: FontSystem,
    swash: SwashCache,
    viewport: Viewport,
    atlas: TextAtlas,
    text: TextRenderer,
    size: [u32; 2],
    cell_size: [u32; 2],
    // 同一限帧周期内一格可写入多次，只保留最后一次，按行列顺序合批。
    cells: BTreeMap<
        (u32, u32),
        (
            Cell,
            bool,
            u8,
            Option<u32>,
            [i32; 8],
            bool,
            [u8; 3],
            Decoration,
        ),
    >,
    pub(super) origin: [u32; 2],
    overflow: std::collections::BTreeSet<(u32, u32)>,
    skin: Skin,
    geometry: Option<(u32, u32, u64)>,
    dirty: std::collections::BTreeSet<(u32, u32)>,
    offset: [u32; 2],
    // 按视口容量缓存近期文字的排版结果。滚动后即使文字所在的屏幕槽位改变也可复用。
    layouts: labels::Layouts,
    first: bool,
}

impl TableRenderer {
    pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

    /// 宿主提供已初始化的设备和字体库，多个表格可共用同一 GPU 设备。
    /// 基准格尺寸用于字体和控件，Grid 另外提交可变行列的实际矩形。
    pub fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        fonts: FontSystem,
        platform: Platform,
        size: [u32; 2],
        cell_size: [u32; 2],
    ) -> Result<Self, &'static str> {
        let [width, height] = size;
        if size
            .iter()
            .any(|&v| v == 0 || v > device.limits().max_texture_dimension_2d)
            || cell_size.iter().any(|&v| v < 12 || v > 16384)
        {
            return Err("视口超出设备限制或单元格尺寸不合法");
        }
        let view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("yl_table 持久内容"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: Self::FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let shader = device.create_shader_module(wgpu::include_wgsl!("shaders/rect.wgsl"));
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("yl_table 单元格背景"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Rect>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Unorm8x4, 2 => Float32x4,3=>Float32x4,4=>Float32x4,5=>Unorm8x4,6=>Unorm8x4,7=>Float32x2,8=>Float32x2,9=>Float32x2,10=>Unorm8x4,11=>Float32x4,12=>Float32x4,13=>Unorm8x4,14=>Float32x4,15=>Float32x4],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(Self::FORMAT.into())],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            multisample: Default::default(),
            depth_stencil: None,
            multiview_mask: None,
            cache: None,
        });
        let arrows = arrows::Arrows::new(&device, &pipeline);
        let images = images::bind(&device, &queue, &pipeline, 1, &[0; 4]);
        let cache = Cache::new(&device);
        let mut viewport = Viewport::new(&device, &cache);
        viewport.update(&queue, Resolution { width, height });
        let mut atlas = TextAtlas::new(&device, &queue, &cache, Self::FORMAT);
        let text = TextRenderer::new(&mut atlas, &device, Default::default(), None);
        Ok(Self {
            clock: FrameClock::new(platform),
            device,
            queue,
            view,
            clear: wgpu::Color::WHITE,
            pipeline,
            images,
            ratios: vec![],
            arrows,
            instances: None,
            fonts,
            swash: SwashCache::new(),
            viewport,
            atlas,
            text,
            size,
            cell_size,
            cells: Default::default(),
            origin: [0, 0],
            overflow: Default::default(),
            skin: Default::default(),
            geometry: None,
            dirty: Default::default(),
            offset: [0, 0],
            layouts: Default::default(),
            first: true,
        })
    }

    /// 仅导出当前帧真正被截断的逻辑坐标。缓存平移后宿主仍可直接按行列查询。
    pub fn overflow_cells(&self) -> Vec<u32> {
        self.overflow
            .iter()
            .flat_map(|&(r, c)| [r + self.origin[0], c + self.origin[1]])
            .collect()
    }
    pub fn size(&self) -> [u32; 2] {
        self.size
    }
    pub fn cell_size(&self) -> [u32; 2] {
        self.cell_size
    }

    // 整行、整列部分已经由 Grid 映射到新数据。剩下的格内偏移会移动网格线，
    // 此时须重建视口底色，避免旧边框残留；相同偏移的更新仍走逐格脏区。
    pub(super) fn set_offset(&mut self, x: u32, y: u32) {
        if self.offset == [x, y] {
            return;
        }
        self.offset = [x, y];
        self.first = true;
        self.dirty.clear();
        self.cells.clear();
        self.overflow.clear();
        self.clock.invalidate();
    }

    pub fn set_max_fps(&mut self, cap: Option<NonZeroU32>) {
        self.clock.set_max_fps(cap);
    }
    pub fn max_fps(&self) -> Option<u32> {
        self.clock.max_fps()
    }
    pub fn poll(&self, now: Duration) -> Decision {
        self.clock.poll(now)
    }
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }
    // 更换整张表时重置旧单元格，保留管线、字体和 GPU 资源。
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn reset_surface(&mut self, clear: [u8; 3]) {
        let [r, g, b] = clear.map(|c| f64::from(c) / 255.);
        self.clear = wgpu::Color { r, g, b, a: 1. };
        self.geometry = None;
        self.first = true;
        self.cells.clear();
        self.dirty.clear();
        self.overflow.clear();
        self.clock.invalidate();
    }
    pub fn pending_cells(&self) -> usize {
        self.dirty.len()
    }

    /// 返回 true 表示宿主应取消空闲等待并重新调度。相同值和视口外的写入不唤醒 GPU。
    pub fn set_cell(&mut self, row: u32, col: u32, cell: Cell) -> bool {
        self.set_label(row, col, cell, false)
    }

    /// 上一次渲染实际新建的文字排版数量，可用于识别跨屏滚动时的缓存失效。
    pub fn layout_misses(&self) -> usize {
        self.layouts.misses
    }

    pub(super) fn set_label(&mut self, row: u32, col: u32, cell: Cell, numeric: bool) -> bool {
        self.set_controlled(row, col, cell, numeric, 0)
    }

    pub(super) fn set_controlled(
        &mut self,
        row: u32,
        col: u32,
        cell: Cell,
        numeric: bool,
        control: u8,
    ) -> bool {
        self.set_styled(row, col, cell, numeric, control, None)
    }

    pub(super) fn set_styled(
        &mut self,
        row: u32,
        col: u32,
        cell: Cell,
        numeric: bool,
        control: u8,
        error: Option<u32>,
    ) -> bool {
        let [w, h] = self.cell_size;
        if row >= (self.size[1] + self.offset[1]).div_ceil(h)
            || col >= (self.size[0] + self.offset[0]).div_ceil(w)
        {
            return false;
        }
        self.set_box(
            row,
            col,
            cell,
            numeric,
            control,
            error,
            [
                (col * w) as i32 - self.offset[0] as i32,
                (row * h) as i32 - self.offset[1] as i32,
                w as i32,
                h as i32,
                0,
                0,
                self.size[0] as i32,
                self.size[1] as i32,
            ],
            false,
            [
                if matches!(control & 127, 2 | 3 | 8..=127) {
                    1
                } else {
                    0
                },
                1,
                0,
            ],
            Default::default(),
        )
    }
    pub(super) fn use_skin(&mut self, skin: &Skin, geometry: Option<(u32, u32, u64)>) {
        if self.skin != *skin || self.geometry != geometry {
            if self.skin.arrows != skin.arrows {
                self.arrows.upload(&self.queue, &skin.arrows);
            }
            self.skin = skin.clone();
            self.geometry = geometry;
            self.first = true;
            self.cells.clear();
            self.overflow.clear();
            self.dirty.clear();
            self.clock.invalidate();
        }
    }
    pub(super) fn set_box(
        &mut self,
        row: u32,
        col: u32,
        cell: Cell,
        numeric: bool,
        control: u8,
        error: Option<u32>,
        bounds: [i32; 8],
        focused: bool,
        align: [u8; 3],
        decoration: Decoration,
    ) -> bool {
        let cell = (
            cell, numeric, control, error, bounds, focused, align, decoration,
        );
        if self.cells.get(&(row, col)) == Some(&cell) {
            return false;
        }
        self.cells.insert((row, col), cell);
        self.dirty.insert((row, col));
        self.clock.invalidate();
        true
    }

    /// 只为已变化的单元格准备字形。所有背景实例先合批覆盖旧内容，文字再按格裁剪。
    /// 未通过限帧检查或处于空闲状态时，直接返回调度结果，不分配缓冲区。
    pub fn render(&mut self, now: Duration) -> Result<Decision, String> {
        self.render_with_output(now, |_, _| {}).map(|(decision, _)| decision)
    }

    /// 让像素宿主把纹理复制追加到绘制指令中，共用一次 GPU 提交。
    pub(super) fn render_with_output(
        &mut self,
        now: Duration,
        output: impl FnOnce(&mut wgpu::CommandEncoder, &wgpu::Texture),
    ) -> Result<(Decision, Option<wgpu::SubmissionIndex>), String> {
        let decision = self.poll(now);
        if decision != Decision::Redraw {
            return Ok((decision, None));
        }
        let [width, height] = self.size;
        let mut rects = Vec::with_capacity(self.dirty.len());
        self.layouts.begin();
        let mut layouts = Vec::with_capacity(self.dirty.len());
        for &(row, col) in &self.dirty {
            self.overflow.remove(&(row, col));
            let (cell, numeric, control, error, bounds, focused, align, decoration) =
                &self.cells[&(row, col)];
            let [x, y, w, h, l, t, right_bound, bottom] = *bounds;
            let (w, h) = (w as u32, h as u32);
            let skin = &self.skin;
            let stroke = skin.stroke.min(w.min(h) / 3);
            let gap = skin.gap.min(w.min(h) / 4);
            let mut ink = if cell.background[1] > 140 {
                Color::rgb(39, 52, 71)
            } else {
                Color::rgb(228, 238, 249)
            };
            if let Some([r, g, b]) = decoration.ink {
                ink = Color::rgb(r, g, b)
            }
            let [r, g, b] = cell.background;
            let [mr, mg, mb] = error
                .map(|rgb| [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8])
                .unwrap_or(skin.focus);
            let [lr, lg, lb] = skin.line;
            let state = if error.is_some() {
                255
            } else if *focused {
                128
            } else {
                0
            };
            // 拖动只改变可用空间。字号、图标和步进热区始终取基准行高，避免随行列缩放。
            let unit = self.cell_size[1];
            let cy = h as f32 * 0.5 + (align[1] as f32 - 1.) * h.saturating_sub(unit) as f32 * 0.5;
            let margin = (skin.padding as f32 + unit as f32 * 0.55).min(w as f32 * 0.5);
            let cx = match align[0] {
                0 => margin,
                2 => w as f32 - margin,
                _ => w as f32 * 0.5,
            };
            rects.push(Rect {
                bounds: [
                    2. * x as f32 / width as f32 - 1.,
                    1. - 2. * y as f32 / height as f32,
                    2. * w as f32 / width as f32,
                    -2. * h as f32 / height as f32,
                ],
                color: [r, g, b, 255],
                end: decoration.end,
                uv: decoration.uv,
                params: decoration.params,
                tag: decoration.tag,
                badge: [0.; 4],
                picture: [0.; 4],
                control: [
                    w as f32,
                    h as f32,
                    if let Some(open) = decoration.expansion {
                        if open {
                            130.
                        } else {
                            129.
                        }
                    } else if decoration.progress.is_some() {
                        128.
                    } else {
                        (control & 127) as f32
                    },
                    (control >> 7) as f32,
                ],
                clip: [l as f32, t as f32, right_bound as f32, bottom as f32],
                shape: [gap as f32, skin.radius as f32, stroke as f32, unit as f32],
                mark: [mr, mg, mb, state],
                line: [lr, lg, lb, skin.unit.min(255) as u8],
                arrows: decoration.progress.map_or(self.arrows.enabled, |v| [v, 0.]),
                center: [cx, cy],
                outer: skin.outer.map(|v| v as f32),
            });
            // 开关只绘制轨道和滑块。数字输入框、下拉与日历在右侧预留按钮区。
            let reserve = match control & 127 {
                2 | 3 | 8..=127 => continue,
                1 | 4 | 5 | 6 => (unit * 7).div_ceil(10),
                _ => 0,
            };
            let inset = skin.padding.max(gap + skin.unit) as i32;
            // 图片与文字共用内容区，优先避开尾部操作按钮。标签宽度使用真实字形的前进宽度。
            let rect = rects.last_mut().unwrap();
            let mut space = (w as f32 - (stroke + reserve) as f32 - 2. * inset as f32).max(0.);
            let mut leading = 0.;
            if decoration.params[3] > 0. {
                if let Some(&ratio) = self.ratios.get(decoration.params[3] as usize - 1) {
                    let size = if decoration.size == 0 {
                        unit as f32 * 0.5
                    } else {
                        decoration.size as f32 * skin.unit as f32
                    };
                    let side = size
                        .min(space)
                        .min(h.saturating_sub(2 * gap + stroke) as f32);
                    let iw = side * ratio.min(1.);
                    let ih = side / ratio.max(1.);
                    let offset = if cell.text.is_empty() {
                        (space - iw) * align[0] as f32 * 0.5
                    } else {
                        0.
                    };
                    rect.picture = [
                        (inset as f32 + offset).round(),
                        (cy - ih * 0.5)
                            .clamp(gap as f32, (h as f32 - ih - gap as f32).max(gap as f32))
                            .round(),
                        iw,
                        ih,
                    ];
                    leading = iw + unit as f32 * 0.12;
                    space = (space - leading).max(0.);
                }
            }
            let tag_pad = if decoration.tag[3] != 0 && decoration.progress.is_none() {
                (unit as f32 * 0.16).round().min(space / 2.)
            } else {
                0.
            };
            // 用相同字体测量独立的单位后缀。空间不足时优先保留数值与控件，单位可在详情中查看。
            let suffix = decoration.unit.as_str();
            let suffix_gap = (unit as f32 * 0.12).round() + tag_pad;
            let mut suffix_width = 0.;
            if !suffix.is_empty() && !cell.text.is_empty() {
                let width = self
                    .layouts
                    .prepare(suffix, self.cell_size, &mut self.fonts)
                    + suffix_gap;
                if space - 2. * tag_pad - width >= unit as f32 * 0.38 {
                    suffix_width = width;
                    space -= width;
                } else if row < u32::MAX - 16384 {
                    self.overflow.insert((row, col));
                }
            }
            let available = space - 2. * tag_pad;
            let right = (x + w as i32 - stroke as i32 - inset - reserve as i32 - tag_pad as i32)
                .min(right_bound);
            let mut left = x as f32 + inset as f32 + leading + tag_pad;
            let text_top = y as f32 + cy - unit as f32 * 0.5;
            let clip = [
                l.max(x + gap as i32),
                t.max(y + gap as i32),
                right,
                bottom.min(y + h as i32 - stroke as i32 - gap as i32),
            ];
            if clip[0] >= clip[2] || clip[1] >= clip[3] {
                if w <= stroke + reserve + 2 * inset as u32
                    && !cell.text.is_empty()
                    && row < u32::MAX - 16384
                {
                    self.overflow.insert((row, col));
                }
                continue;
            }
            let mut content = cell.text.as_str();
            // 空值提示只进入排版缓存，不写入业务数据或剪贴板。
            if content.is_empty() && error.is_some() {
                ink = Color::rgb(154, 166, 184);
                content = match control & 127 {
                    4 => "请选择",
                    5 => "请选择日期",
                    1 | 6 => "请输入",
                    _ => "",
                };
            }
            let (prefix, label) = if *control == 7 {
                content.strip_prefix("* ").map_or((0., content), |s| {
                    (
                        self.layouts.prepare("*", self.cell_size, &mut self.fonts)
                            + unit as f32 * 0.1,
                        s,
                    )
                })
            } else {
                (0., content)
            };
            let advance = prefix
                + labels::fragments(label, *numeric)
                    .map(|part| self.layouts.prepare(part, self.cell_size, &mut self.fonts))
                    .sum::<f32>();
            if tag_pad > 0. && !content.is_empty() {
                let tw = advance.min(available) + 2. * tag_pad;
                let th = (unit as f32 * 0.6).min(h.saturating_sub(2 * gap + stroke) as f32);
                rect.badge = [
                    (inset as f32 + leading + (space - tw) * align[0] as f32 * 0.5).round(),
                    (cy - th * 0.5).round(),
                    tw,
                    th,
                ];
            }
            if advance > available && !label.is_empty() {
                // 按实际可用高度排版，不改变用户拖动指定的行高。末行仍放不下时显示省略号。
                let pitch = (unit as f32 * 0.52).ceil().max(1.);
                let inner = h.saturating_sub(2 * gap + stroke) as f32;
                let limit = if align[2] != 0 && tag_pad == 0. {
                    (inner / pitch).floor().max(1.) as usize
                } else {
                    1
                };
                let (lines, truncated) = self.layouts.fit_lines(
                    label,
                    available - prefix,
                    limit,
                    self.cell_size,
                    &mut self.fonts,
                );
                if truncated && !cell.text.is_empty() && row < u32::MAX - 16384 {
                    self.overflow.insert((row, col));
                }
                let block = lines.len() as f32 * pitch;
                let start = if lines.len() <= 1 {
                    text_top
                } else {
                    y as f32
                        + gap as f32
                        + (inner - block).max(0.) * align[1] as f32 * 0.5
                        + (pitch - unit as f32) * 0.5
                };
                let line_count = lines.len();
                for (i, line) in lines.into_iter().enumerate() {
                    let line_w = self.layouts.prepare(&line, self.cell_size, &mut self.fonts);
                    let pos = left
                        + ((available - prefix - line_w).max(0.) * align[0] as f32 * 0.5).round();
                    let top = (start + i as f32 * pitch).round();
                    if i == 0 && prefix > 0. {
                        let [sr, sg, sb] = skin.star;
                        layouts.push((clip, top, pos, Cow::Borrowed("*"), Color::rgb(sr, sg, sb)));
                    }
                    if i + 1 == line_count && suffix_width > 0. {
                        layouts.push((
                            clip,
                            top,
                            pos + prefix + line_w + suffix_gap,
                            Cow::Borrowed(suffix),
                            ink,
                        ));
                    }
                    layouts.push((clip, top, pos + prefix, Cow::Owned(line), ink));
                }
                continue;
            }
            left += ((available - advance).max(0.) * align[0] as f32 * 0.5).round();
            if *control == 7 {
                if let Some(label) = content.strip_prefix("* ") {
                    let advance = self.layouts.prepare("*", self.cell_size, &mut self.fonts);
                    let [sr, sg, sb] = skin.star;
                    layouts.push((
                        clip,
                        text_top,
                        left,
                        Cow::Borrowed("*"),
                        Color::rgb(sr, sg, sb),
                    ));
                    left += advance + unit as f32 * 0.1;
                    content = label;
                }
            }
            if suffix_width > 0. {
                layouts.push((
                    clip,
                    text_top,
                    left + advance + suffix_gap,
                    Cow::Borrowed(suffix),
                    ink,
                ));
            }
            for part in labels::fragments(content, *numeric) {
                if left >= right as f32 {
                    break;
                }
                let advance = self.layouts.prepare(part, self.cell_size, &mut self.fonts);
                layouts.push((clip, text_top, left, Cow::Borrowed(part), ink));
                left += advance;
            }
        }
        let areas = layouts
            .iter()
            .map(|&(clip, top, left, ref key, ink)| TextArea {
                buffer: self.layouts.get(key),
                left,
                top,
                scale: 1.,
                bounds: TextBounds {
                    left: clip[0],
                    top: clip[1],
                    right: clip[2],
                    bottom: clip[3],
                },
                default_color: ink,
                custom_glyphs: &[],
            });
        self.text
            .prepare(
                &self.device,
                &self.queue,
                &mut self.fonts,
                &mut self.atlas,
                &self.viewport,
                areas,
                &mut self.swash,
            )
            .map_err(|e| e.to_string())?;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            // 首帧清空整张纹理。后续必须 Load，交换链的下一张纹理无法保证保留旧画面。
            let load = if self.first {
                wgpu::LoadOp::Clear(self.clear)
            } else {
                wgpu::LoadOp::Load
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            if !rects.is_empty() {
                // 只在脏格数量超过现有容量时扩容。后续通过队列按提交顺序更新，
                // 即使上一帧仍在 GPU 执行，也无需等待或回读缓冲区。
                let data = bytemuck::cast_slice::<Rect, u8>(&rects);
                let bytes = data.len() as u64;
                if self.instances.as_ref().map_or(true, |b| b.size() < bytes) {
                    self.instances = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("yl_table 可复用的矩形实例"),
                        size: bytes.next_power_of_two(),
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    }));
                }
                let instances = self.instances.as_ref().unwrap();
                self.queue.write_buffer(instances, 0, data);
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &self.arrows.bindings, &[]);
                pass.set_bind_group(1, &self.images, &[]);
                pass.set_vertex_buffer(0, instances.slice(..));
                pass.draw(0..4, 0..rects.len() as u32);
                self.text
                    .render(&self.atlas, &self.viewport, &mut pass)
                    .map_err(|e| e.to_string())?;
            }
        }
        output(&mut encoder, self.view.texture());
        let submitted = self.queue.submit([encoder.finish()]);
        self.atlas.trim();
        self.layouts.trim(self.cells.len());
        self.first = false;
        self.dirty.clear();
        self.clock.submitted(now);
        Ok((Decision::Redraw, Some(submitted)))
    }
}
