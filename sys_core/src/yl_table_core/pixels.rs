//! 无交换链宿主使用的像素表格。布局、命中和绘制与原生表格共用 Grid，
//! 仅在宿主显式请求一帧时回读。设备轮询应在独立渲染线程进行。
pub mod resize;
use super::{request_table_device, FontLibrary, Grid, Platform, TableRenderer};
use serde_json::json;
use std::{collections::BTreeMap, sync::Arc, time::Instant};

/// 视口、滚动偏移均为物理像素。列宽为设计尺寸，行号不含表头。
#[derive(Clone, Debug)]
pub struct PixelInput {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub widths: Vec<u32>,
    /// 仅保存用户调整过的行，表头为第 0 行，单位与列宽相同。
    pub row_heights: BTreeMap<u32, u32>,
    pub dark: bool,
    pub count: u32,
    pub selected: i32,
    pub hovered: i32,
    pub x: u32,
    pub y: u32,
    /// 首列图标编号从 1 开始，0 表示不绘制。
    pub icons: Arc<[u32]>,
}

impl PixelInput {
    fn same_layout(&self, other: &Self) -> bool {
        self.width == other.width
            && self.height == other.height
            && self.scale == other.scale
            && self.widths == other.widths
            && self.row_heights == other.row_heights
            && self.count == other.count
            && self.dark == other.dark
    }

    fn grid(&self, row: u32) -> Result<Grid, String> {
        let rows = self.count.checked_add(1).ok_or("表格行数越界")?;
        let mut grid = Grid::new(rows, self.widths.len() as u32, 144, row)?;
        grid.show_cell_focus = false;
        grid.row_icons = self.icons.clone();
        if self.dark {
            grid.row_colors = [[27, 35, 45], [33, 43, 55]];
        }
        let scale = f64::from(self.scale);
        let mut left = self.width;
        let mut widths = BTreeMap::new();
        for (i, &width) in self.widths.iter().enumerate() {
            let mut px = (f64::from(width.max(36)) * scale).round() as u32;
            if i + 1 == self.widths.len() {
                px = px.max(left);
            }
            widths.insert(i, f64::from(px) / scale);
            left = left.saturating_sub(px);
        }
        let border = if self.dark { "#303b48" } else { "#e4e8ed" };
        grid.set_layout(
            &json!({
                "rowHeights": self.row_heights, "stickyHeader": true, "columnWidths": widths, "align": "left",
                "verticalAlign": "middle", "padding": 12, "wrap": false,
                "borderColor": border
            })
            .to_string(),
            scale,
        )?;
        Ok(grid)
    }

    fn style(&self, grid: &mut Grid, old: Option<&Self>) -> Result<(), String> {
        let (header, ink, selected, accent) = if self.dark {
            ("#11161d", "#e2e8f0", "#18352c", "#43ba98")
        } else {
            ("#f4f6f8", "#243140", "#edf7f3", "#168568")
        };
        let mut rows = BTreeMap::new();
        // 指针移过行时只覆盖新旧选中、悬停行。文件图标属于数据快照，不随鼠标重新解析。
        if let Some(old) = old {
            for index in [old.hovered, old.selected] {
                if (index as u32) < self.count {
                    rows.insert(index as u32 + 1, json!({}));
                }
            }
        }
        rows.insert(0, json!({"background": header}));
        if (self.hovered as u32) < self.count {
            rows.insert(self.hovered as u32 + 1, json!({"background": header}));
        }
        if (self.selected as u32) < self.count {
            rows.insert(
                self.selected as u32 + 1,
                json!({"background": selected, "color": accent}),
            );
        }
        if old.is_some() {
            return grid.set_render(&json!({"rows": rows}).to_string(), false);
        }
        grid.set_render(
            &json!({
                "table": {"color": ink}, "rows": rows
            })
            .to_string(),
            true,
        )
    }
}

struct Images {
    side: u32,
    bytes: Vec<u8>,
    ratios: Vec<f32>,
}

type BufferPool = Arc<std::sync::Mutex<Vec<wgpu::Buffer>>>;

struct Target {
    renderer: TableRenderer,
    pool: BufferPool,
    stride: u32,
}

/// 已提交的像素帧。宿主可以在另一线程领取结果，不必阻塞下一帧的文字布局与绘制。
pub struct PixelReadback {
    device: wgpu::Device,
    submitted: wgpu::SubmissionIndex,
    mapped: std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    buffer: wgpu::Buffer,
    pool: BufferPool,
    stride: usize,
    row: usize,
    height: usize,
}

impl Target {
    fn submit(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, now: std::time::Duration)
        -> Result<PixelReadback, String>
    {
        let [width, height] = self.renderer.size();
        let stride = self.stride;
        let free = self.pool.lock().unwrap().pop();
        let buffer = free.unwrap_or_else(|| device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("表格像素回读"),
            size: u64::from(stride) * u64::from(height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }));
        let copy = |encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture| {
            encoder.copy_texture_to_buffer(
                texture.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0, bytes_per_row: Some(stride), rows_per_image: None,
                    },
                },
                texture.size(),
            );
        };
        let (_, submission) = self.renderer.render_with_output(now, copy)?;
        let submitted = submission.unwrap_or_else(|| {
            // 持久纹理没有脏格时，显式请求的快照仍需要完整像素。
            let mut encoder = device.create_command_encoder(&Default::default());
            copy(&mut encoder, self.renderer.view().texture());
            queue.submit([encoder.finish()])
        });
        let (tx, mapped) = std::sync::mpsc::sync_channel(1);
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        Ok(PixelReadback {
            device: device.clone(), submitted, mapped, buffer, pool: self.pool.clone(),
            stride: stride as usize, row: width as usize * 4, height: height as usize,
        })
    }
}

impl PixelReadback {
    pub fn finish(self, pixels: &mut [u8]) -> Result<(), String> {
        if pixels.len() != self.row * self.height {
            return Err("RGBA 像素缓冲区长度不匹配".into());
        }
        // 只等本帧，不能把随后提交的帧也算进本次等待。
        self.device.poll(wgpu::PollType::Wait {
            submission_index: Some(self.submitted), timeout: None,
        }).map_err(|e| e.to_string())?;
        self.mapped.recv().map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
        {
            let bytes = self.buffer.slice(..).get_mapped_range().map_err(|e| e.to_string())?;
            if self.row == self.stride {
                pixels.copy_from_slice(&bytes);
            } else {
                for (dst, src) in pixels.chunks_exact_mut(self.row).zip(bytes.chunks_exact(self.stride)) {
                    dst.copy_from_slice(&src[..self.row]);
                }
            }
        }
        self.buffer.unmap();
        let mut free = self.pool.lock().unwrap();
        if free.len() < 2 { free.push(self.buffer); }
        Ok(())
    }
}

pub struct PixelTable {
    device: wgpu::Device,
    queue: wgpu::Queue,
    fonts: FontLibrary,
    target: Option<Target>,
    images: Option<Images>,
    layout: Option<(PixelInput, Grid)>,
    start: Instant,
}

impl PixelTable {
    pub async fn new() -> Result<Self, String> {
        let (_, device, queue) = request_table_device(&wgpu::Instance::default(), None).await?;
        Ok(Self {
            device,
            queue,
            fonts: FontLibrary::new(),
            target: None,
            images: None,
            layout: None,
            start: Instant::now(),
        })
    }

    /// 字体注册只在宿主显式切换时执行。使旧字形缓存失效，保留设备和图集。
    pub fn set_font(&mut self, bytes: &'static [u8], family: &str) -> Result<(), String> {
        let mut fonts = FontLibrary::new();
        fonts.register_static(bytes)?;
        fonts.select(family)?;
        self.fonts = fonts;
        self.target = None;
        self.layout = None;
        Ok(())
    }

    /// 图集按编号顺序传入，每张图片为 side × side 个 RGBA 像素。
    pub fn set_icons(&mut self, side: u32, rgba: Vec<u8>) -> Result<(), String> {
        if !(1..=1024).contains(&side) {
            return Err("图标尺寸无效".into());
        }
        let len = (side * side * 4) as usize;
        let count = rgba.len() / len;
        if !(1..=64).contains(&count) || rgba.len() != len * count {
            return Err("图标数量或像素长度无效".into());
        }
        let ratios = vec![1.; count];
        if let Some(target) = &mut self.target {
            target.renderer.set_render_images(side, &rgba, &ratios)?;
        }
        self.images = Some(Images {
            side,
            bytes: rgba,
            ratios,
        });
        Ok(())
    }

    /// 只在可见区域索取单元格。source 的第 0 行是表头，数据行从 1 开始。
    pub fn render(
        &mut self,
        input: &PixelInput,
        source: impl FnMut(u32, u32) -> String,
    ) -> Result<Vec<u8>, String> {
        let mut pixels = vec![0; self.byte_len(input)?];
        self.render_into(input, source, &mut pixels)?;
        Ok(pixels)
    }

    fn byte_len(&self, input: &PixelInput) -> Result<usize, String> {
        let limits = self.device.limits();
        if [input.width, input.height]
            .iter()
            .any(|&n| n == 0 || n > limits.max_texture_dimension_2d)
        {
            return Err("无效的像素视口尺寸".into());
        }
        let len = u64::from(input.width) * u64::from(input.height) * 4;
        if len > limits.max_buffer_size {
            return Err("表格像素超出缓冲区限制".into());
        }
        usize::try_from(len).map_err(|_| "像素数量溢出".into())
    }

    /// 直接填充宿主的紧密 RGBA 存储，省去中间 Vec 的分配和整帧拷贝。
    pub fn render_into(
        &mut self,
        input: &PixelInput,
        source: impl FnMut(u32, u32) -> String,
        pixels: &mut [u8],
    ) -> Result<(), String> {
        self.render_tagged_into(input, source, |_, _, _| None, pixels)
    }

    /// 标签回调按可见单元格求值，不遍历原始快照，也不需要构造逐行 JSON。
    pub fn render_tagged_into(
        &mut self,
        input: &PixelInput,
        source: impl FnMut(u32, u32) -> String,
        tag: impl Fn(u32, u32, &str) -> Option<super::CellTag>,
        pixels: &mut [u8],
    ) -> Result<(), String> {
        if pixels.len() != self.byte_len(input)? {
            return Err("RGBA 像素缓冲区长度不匹配".into());
        }
        self.submit_tagged(input, source, tag)?.finish(pixels)
    }

    /// 返回已提交的帧，沿用同步接口的输入格式。宿主负责限制在途帧数。
    pub fn submit_tagged(
        &mut self,
        input: &PixelInput,
        mut source: impl FnMut(u32, u32) -> String,
        tag: impl Fn(u32, u32, &str) -> Option<super::CellTag>,
    ) -> Result<PixelReadback, String> {
        self.byte_len(input)?;
        if !(0.5..=16.).contains(&input.scale) || !(1..=16384).contains(&input.widths.len()) {
            return Err("缩放或列数无效".into());
        }
        let row = (42. * input.scale).round() as u32;
        let size = [input.width, input.height];
        if !self
            .layout
            .as_ref()
            .is_some_and(|(old, _)| old.same_layout(input))
        {
            let mut grid = input.grid(row)?;
            input.style(&mut grid, None)?;
            if !self
                .target
                .as_ref()
                .is_some_and(|t| t.renderer.size() == size && t.renderer.cell_size()[1] == row)
            {
                let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
                let stride = input
                    .width
                    .checked_mul(4)
                    .ok_or("表格过宽")?
                    .div_ceil(align)
                    .checked_mul(align)
                    .ok_or("表格过宽")?;
                let bytes = u64::from(stride) * u64::from(input.height);
                if bytes > self.device.limits().max_buffer_size {
                    return Err("回读缓冲区超过设备限制".into());
                }
                let mut renderer = TableRenderer::new(
                    self.device.clone(),
                    self.queue.clone(),
                    self.fonts.clone().into_system(),
                    Platform::Desktop,
                    size,
                    [144, row],
                )?;
                if let Some(images) = &self.images {
                    renderer.set_render_images(images.side, &images.bytes, &images.ratios)?;
                }
                self.target = Some(Target {
                    renderer,
                    pool: Default::default(),
                    stride,
                });
            }
            let clear = if input.dark { [27, 35, 45] } else { [255; 3] };
            self.target.as_mut().unwrap().renderer.reset_surface(clear);
            self.layout = Some((input.clone(), grid));
        }
        let (old, grid) = self.layout.as_mut().unwrap();
        if !Arc::ptr_eq(&old.icons, &input.icons) {
            grid.row_icons = input.icons.clone();
            old.icons = input.icons.clone();
        }
        if old.hovered != input.hovered || old.selected != input.selected {
            input.style(grid, Some(old))?;
            old.hovered = input.hovered;
            old.selected = input.selected;
        }
        let target = self.target.as_mut().unwrap();
        grid.scroll_to(input.x, input.y, input.width, input.height);
        grid.paint_tagged(&mut target.renderer, |r, c| Ok::<_, String>(source(r, c)), tag)?;
        target.submit(&self.device, &self.queue, self.start.elapsed())
    }

    /// 用已呈现帧的实际偏移命中等高行，不用等待绘制线程或预测正在排队的帧。
    pub fn hit_row(top: u32, row_height: u32, count: u32, local_y: i32) -> i32 {
        if row_height == 0 || local_y < 0 || (local_y as u32) < row_height {
            return -1;
        }
        let index = top.saturating_add(local_y as u32) / row_height - 1;
        if index >= count {
            -1
        } else {
            i32::try_from(index).unwrap_or(-1)
        }
    }

    /// 保持固定表头，只有目标行移出可见区域时才改变纵向偏移。
    pub fn jump(top: u32, row_height: u32, viewport_height: u32, target: u32) -> u32 {
        if row_height == 0 {
            return top;
        }
        let first = target.saturating_mul(row_height);
        let bottom = first.saturating_add(row_height.saturating_mul(2));
        top.max(bottom.saturating_sub(viewport_height)).min(first)
    }

    /// 命中结果为从零开始的数据行和列，表头与空白区域不返回行号。
    pub fn hit(&self, x: u32, y: u32) -> Option<(u32, u32)> {
        let (input, grid) = self.layout.as_ref()?;
        if x >= input.width || y >= input.height {
            return None;
        }
        let point = grid.hit(x, y);
        let rect = grid.cell_box(point[0], point[1]);
        if y as i32 >= rect[1] + rect[3] || x as i32 >= rect[0] + rect[2] {
            return None;
        }
        Some((point[0].checked_sub(1)?, point[1]))
    }

    /// 同一提交的省略坐标，按表头为 0 的行列号成对排列。下一次提交前随帧保存。
    pub fn overflow_cells(&self) -> Vec<u32> {
        self.target.as_ref().map(|t| t.renderer.overflow_cells()).unwrap_or_default()
    }

    pub fn extent(&self) -> [u32; 2] {
        self.layout.as_ref().map_or([0; 2], |(_, grid)| {
            let size = grid.extent();
            [size[0], size[1]]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> PixelInput {
        PixelInput {
            width: 301,
            height: 126,
            scale: 1.,
            widths: vec![128, 100],
            row_heights: Default::default(),
            dark: false,
            count: 1_000_000,
            selected: -1,
            hovered: -1,
            x: 0,
            y: 0,
            icons: Default::default(),
        }
    }

    #[test]
    fn details_follow_presented_row_geometry_and_ignore_blank_space() {
        let mut frame = sample();
        frame.count = 1;
        let mut cache = None;
        resize::Layout::update(&mut cache, frame).unwrap();
        let layout = cache.unwrap();
        assert_eq!(layout.overflow_hit(&[1, 0], 8, 44), Some((1, 0)));
        assert_eq!(layout.overflow_hit(&[1, 0], 8, 40), None);
        assert_eq!(layout.overflow_hit(&[1, 0], 8, 99), None);
        assert_eq!(layout.overflow_hit(&[1, 0], 130, 44), None);
        assert_eq!(layout.overflow_hit(&[], 8, 44), None);
    }

    #[test]
    fn resize_uses_the_presented_frame_for_hits_and_actions() {
        let mut input = sample();
        let mut cache = None;
        resize::Layout::update(&mut cache, input.clone()).unwrap();
        let layout = cache.as_ref().unwrap();
        let mut sizes = resize::Sizes::default();
        sizes.drag = layout.target(128, 18);
        assert!(sizes.resize(148, 18));
        assert_eq!(sizes.columns.get(&0), Some(&148));
        sizes.drag = layout.target(50, 84);
        assert!(sizes.resize(50, 104));
        assert_eq!(layout.hit_row(90), 1);

        // 新帧发布后，行命中与操作按钮应一起移到新边界。
        input.widths[0] = sizes.columns[&0];
        input.row_heights = sizes.rows;
        resize::Layout::update(&mut cache, input).unwrap();
        let layout = cache.as_ref().unwrap();
        assert_eq!(layout.hit_row(90), 0);
        assert_eq!(layout.hit_row(104), 1);
        assert_eq!(layout.visible_rows(), (42, 0, vec![0, 62, 104]));
        assert!(layout.target(148, 18).is_some());
    }

    #[test]
    fn stripes_follow_data_rows_and_return_after_highlight() {
        fn color(grid: &Grid, row: u32) -> serde_json::Value {
            let frame: serde_json::Value = serde_json::from_str(&grid.cpu_frame(0)).unwrap();
            frame["cells"].as_array().unwrap().iter()
                .find(|cell| cell[0] == row && cell[1] == 0)
                .unwrap()[4].clone()
        }

        for dark in [false, true] {
            let input = PixelInput { dark, ..sample() };
            let mut grid = input.grid(42).unwrap();
            input.style(&mut grid, None).unwrap();
            grid.scroll_to(0, 0, input.width, input.height);
            let even = color(&grid, 2);
            assert_ne!(color(&grid, 1), even);
            grid.scroll_to(0, 42, input.width, input.height);
            assert_eq!(color(&grid, 2), even);
            let active = PixelInput { selected: 1, hovered: 2, ..input.clone() };
            active.style(&mut grid, Some(&input)).unwrap();
            assert_ne!(color(&grid, 2), even);
            assert_ne!(color(&grid, 3), json!(grid.row_colors[0]));
            input.style(&mut grid, Some(&active)).unwrap();
            assert_eq!(color(&grid, 2), even);
            assert_eq!(color(&grid, 3), json!(grid.row_colors[0]));
        }
    }

    #[test]
    fn sticky_header_and_scaled_columns() {
        let mut input = sample();
        input.scale = 1.5;
        let mut grid = input.grid(63).unwrap();
        assert!(!grid.show_cell_focus);
        assert!(Grid::new(1, 1, 144, 42).unwrap().show_cell_focus);
        grid.scroll_to(0, 63, input.width, input.height);
        assert_eq!(grid.extent(), [342, 63_000_063]);
        assert_eq!(grid.hit(191, 62), [0, 0]);
        assert_eq!(grid.hit(192, 63), [2, 1]);
        assert_eq!(PixelTable::hit_row(63, 63, input.count, 62), -1);
        assert_eq!(PixelTable::hit_row(63, 63, input.count, 63), 1);
        assert_eq!(PixelTable::hit_row(63, 63, 1, 63), -1);
        assert_eq!(PixelTable::jump(63, 63, 126, 0), 0);
        assert_eq!(PixelTable::jump(63, 63, 126, 2), 126);
    }

    #[test]
    #[ignore = "需要可用的原生图形适配器"]
    fn pixel_frame_memory_and_scroll() {
        let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let mut input = sample();
        input.width = 1920;
        input.height = 1080;
        input.widths = vec![192; 10];
        // 交错顺序减小首次加载驱动和频率变化的影响。首帧包含设备与字体初始化。
        for baseline in [true, false, false, true, false, true] {
            let cold = Instant::now();
            let instance = wgpu::Instance::default();
            let (adapter, device, queue) = if baseline {
                let adapter = rt.block_on(instance.request_adapter(&Default::default())).unwrap();
                let (device, queue) = rt.block_on(adapter.request_device(&Default::default())).unwrap();
                (adapter, device, queue)
            } else {
                rt.block_on(request_table_device(&instance, None)).unwrap()
            };
            let mut table = PixelTable {
                device, queue, fonts: FontLibrary::new(), target: None,
                images: None, layout: None, start: Instant::now(),
            };
            let mut pixels = vec![0; table.byte_len(&input).unwrap()];
            input.y = 0;
            let submit = |table: &mut PixelTable, input: &PixelInput| {
                table.submit_tagged(
                    input, |r, c| format!("文件 {r}:{c}"), |_, _, _| None,
                ).unwrap()
            };
            submit(&mut table, &input).finish(&mut pixels).unwrap();
            let first_ms = cold.elapsed().as_millis();
            // 与桌面端一致，最多两帧在途。按完整回读间隔统计吞吐，不含 Slint 合成。
            let mut previous: Option<PixelReadback> = None;
            let mut intervals = Vec::with_capacity(200);
            let mut last = Instant::now();
            for frame in 1..=220 {
                input.y = frame * 42;
                let next = submit(&mut table, &input);
                if let Some(old) = previous.replace(next) {
                    old.finish(&mut pixels).unwrap();
                }
                let now = Instant::now();
                if frame > 20 {
                    intervals.push((now - last).as_micros());
                }
                last = now;
            }
            previous.unwrap().finish(&mut pixels).unwrap();
            intervals.sort_unstable();
            let fps = 200_000_000. / intervals.iter().sum::<u128>() as f64;
            eprintln!("baseline={baseline} cold={first_ms}ms p50={}us p95={}us fps={fps:.1}",
                intervals[99], intervals[189]);
            let info = adapter.get_info();
            if let Some(report) = table.device.generate_allocator_report() {
                eprintln!("{} {:?} baseline={baseline} allocated={} reserved={}",
                    info.name, info.backend, report.total_allocated_bytes, report.total_reserved_bytes);
            } else {
                eprintln!("{} {:?} 不支持分配统计", info.name, info.backend);
            }
        }
    }

    #[test]
    #[ignore = "需要可用的原生图形适配器"]
    fn pixel_frame_reuses_target_and_strips_row_padding() {
        let mut table = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(PixelTable::new())
            .unwrap();
        let mut input = sample();
        let mut calls = 0;
        let first = table
            .render(&input, |r, c| {
                calls += 1;
                format!("{r}:{c}")
            })
            .unwrap();
        assert!(calls <= 8);
        assert_eq!(first.len(), 301 * 126 * 4);
        assert_eq!(table.hit(12, 38), None);
        assert_eq!(table.hit(12, 43), Some((0, 0)));
        input.y = 42;
        input.selected = 1;
        let second = table.render(&input, |r, c| format!("{r}:{c}")).unwrap();
        assert_ne!(first, second);
        assert_eq!(table.hit(12, 43), Some((1, 0)));
        assert_eq!(&first[..301 * 42 * 4], &second[..301 * 42 * 4]);

        // 连续提交两个位置后再读取，验证共享渲染纹理不会覆盖尚未领取的上一帧。
        let a = table.submit_tagged(&sample(), |r, c| format!("{r}:{c}"), |_, _, _| None).unwrap();
        let b = table.submit_tagged(&input, |r, c| format!("{r}:{c}"), |_, _, _| None).unwrap();
        let mut result = vec![0; first.len()];
        a.finish(&mut result).unwrap();
        assert_eq!(result, first);
        b.finish(&mut result).unwrap();
        assert_eq!(result, second);
    }
}
