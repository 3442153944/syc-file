//! 每个表格只保留最后一个待绘制请求。渲染、读回和像素复制都不占用 UI 线程。
use super::{Data, TableFrame, TableRequest, icons, publish, timing::Timing};
use slint::{Image, Model, Rgba8Pixel, SharedPixelBuffer};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, mpsc};
use sys_core::yl_table_core::{CellTag, PixelInput, PixelTable};

/// 只为状态列设置语义色。标签前景与底色成对给出，不受选中行文字颜色影响。
fn status_tag(column: &str, text: &str, dark: bool) -> Option<CellTag> {
    if !column.ends_with("状态") && !matches!(column, "在线" | "连接" | "延迟 ms") {
        return None;
    }
    // 延迟只改变标签配色，原始数值保留给表格显示与排序。
    let value = if column == "延迟 ms" {
        match text.trim().parse::<u64>().ok()? {
            0..=149 => "正常",
            150..=299 => "进行中",
            300..=499 => "等待中",
            _ => "异常",
        }
    } else { text.trim() };
    let (background, foreground) = match value {
        "" | "—" | "-" => return None,
        text if text.starts_with("失败") => {
            if dark { (0x54252e, 0xffb1b8) } else { (0xffe3e5, 0xa72135) }
        }
        "已完成" | "已解决" | "已恢复" | "成功" | "正常" | "运行正常" | "在线" | "启用" | "已启用"
        | "可用" | "有效" | "completed" | "success" | "resolved" | "online" | "active" => {
            if dark { (0x153e32, 0x79e2ba) } else { (0xdaf5e8, 0x106247) }
        }
        "不通" | "已封禁" | "已吊销" | "失败" | "已失败" | "异常" | "无访问权限" | "无法访问" | "读取失败" | "已冻结"
        | "缺少目录" | "冲突" | "failed" | "error" | "blocked" | "conflict" => {
            if dark { (0x54252e, 0xffb1b8) } else { (0xffe3e5, 0xa72135) }
        }
        "等待中" | "排队中" | "已暂停" | "暂停" | "待处理" | "待解锁" | "待确认"
        | "清理中" | "pending" | "paused" | "waiting_unlock" | "unconfirmed" => {
            if dark { (0x4b3417, 0xffcd87) } else { (0xffefce, 0x824800) }
        }
        "进行中" | "上传中" | "下载中" | "同步中" | "处理中" | "uploading" | "downloading"
        | "syncing" | "running" | "processing" => {
            if dark { (0x173b5b, 0xa0d5ff) } else { (0xe1efff, 0x164f92) }
        }
        _ => if dark { (0x303c4b, 0xd6e2ee) } else { (0xe9edf3, 0x445469) },
    };
    let rgb = |n: u32| [(n >> 16) as u8, (n >> 8) as u8, n as u8];
    Some(CellTag { background: rgb(background), foreground: rgb(foreground) })
}

pub(super) struct Job {
    timing: Timing,
    id: u64,
    generation: u64,
    input: PixelInput,
    rows: Data,
    headers: Vec<String>,
    page: icons::Page,
}

impl Job {
    pub fn new(id: u64, generation: u64, r: TableRequest, rows: Data, page: icons::Page, sizes: &super::resize::Sizes) -> Self {
        let headers: Vec<_> = r.columns.iter().map(|s| s.to_string()).collect();
        let widths = (0..headers.len())
            .map(|i| sizes.columns.get(&i).copied().unwrap_or_else(|| r.widths.row_data(i).unwrap_or(144).clamp(36, 16384) as u32))
            .collect();
        let input = PixelInput {
            width: r.w as u32,
            height: r.h as u32,
            scale: r.scale,
            widths,
            row_heights: sizes.rows.clone(),
            dark: r.dark,
            count: rows.len() as u32,
            selected: r.selected,
            hovered: r.hovered,
            x: r.left.max(0) as u32,
            y: r.top.max(0) as u32,
            icons: page.ids.clone(),
        };
        Self {
            timing: Timing::start(),
            id,
            generation,
            input,
            rows,
            headers,
            page,
        }
    }

    fn paint(
        &self,
        table: &mut PixelTable,
        atlas: &mut icons::Atlas,
    ) -> Result<Pending, String> {
        let input = &self.input;
        atlas.bind(table, &self.page, input.dark)?;
        if input.width.saturating_mul(input.height) > 64 * 1024 * 1024 {
            return Err("表格像素超出缓冲区限制".into());
        }
        let readback = table.submit_tagged(
            input,
            |row, col| {
                let line = if row == 0 {
                    Some(&self.headers)
                } else {
                    self.rows.get(row as usize - 1)
                };
                line.and_then(|r| r.get(col as usize))
                    .cloned()
                    .unwrap_or_default()
            },
            |_, col, text| status_tag(self.headers.get(col as usize)?, text, input.dark),
        )?;
        let [w, h] = table.extent();
        let pairs = table.overflow_cells();
        let details = (!pairs.is_empty()).then(|| Details {
            pairs, rows: self.rows.clone(), headers: self.headers.clone(),
        });
        Ok(Pending { readback, extent: [w, h], details })
    }
}

// 同一帧保留不可变行快照引用。后台已经换页或刷新时，气泡仍与眼前的文字对应。
pub(super) struct Details {
    pub pairs: Vec<u32>,
    pub rows: Data,
    pub headers: Vec<String>,
}

struct Pending {
    details: Option<Details>,
    readback: sys_core::yl_table_core::PixelReadback,
    extent: [u32; 2],
}

impl Pending {
    fn finish(self, input: &PixelInput, slot: &mut Option<SharedPixelBuffer<Rgba8Pixel>>) -> Result<Frame, String> {
        // 前台使用上一帧时，后台直接写另一块缓存。仍被持有的帧由 Slint 写时复制保护。
        if slot
            .as_ref()
            .is_some_and(|p| p.width() != input.width || p.height() != input.height)
        {
            *slot = None;
        }
        let pixels = slot.get_or_insert_with(|| SharedPixelBuffer::new(input.width, input.height));
        self.readback.finish(pixels.make_mut_bytes())?;
        let [w, h] = self.extent;
        let max_x = w.saturating_sub(input.width);
        let max_y = h.saturating_sub(input.height);
        Ok(Frame {
            details: self.details,
            pixels: pixels.clone(),
            max_x,
            max_y,
            left: input.x.min(max_x),
            top: input.y.min(max_y),
            row_height: (42. * input.scale).round(),
        })
    }
}

struct Frame {
    details: Option<Details>,
    pixels: SharedPixelBuffer<Rgba8Pixel>,
    max_x: u32,
    max_y: u32,
    left: u32,
    top: u32,
    row_height: f32,
}

impl From<Frame> for TableFrame {
    fn from(f: Frame) -> Self {
        Self {
            // 核心已经将文字、图标和背景合成为不透明纹理。
            pixels: Image::from_rgba8_premultiplied(f.pixels),
            max_x: f.max_x as f32,
            max_y: f.max_y as f32,
            left: f.left as f32,
            top: f.top as f32,
            row_height: f.row_height,
            ..Default::default()
        }
    }
}

// 在途最多两帧：一帧等待 GPU 或复制像素，一帧正在排版提交。
// 通道没有额外队列，背压期间继续由 pending 按表格覆盖过时输入。
struct Submitted {
    timing: Timing,
    id: u64,
    generation: u64,
    input: PixelInput,
    result: Result<Pending, String>,
}

struct Ready {
    timing: Timing,
    generation: u64,
    input: PixelInput,
    result: Result<Frame, String>,
}

fn receive_frames(rx: mpsc::Receiver<Submitted>) {
    let mut buffers = [None, None];
    let ready = Arc::new(Mutex::new(BTreeMap::<u64, Ready>::new()));
    for Submitted { id, generation, input, result, mut timing } in rx {
        buffers.swap(0, 1);
        let result = result.and_then(|frame| frame.finish(&input, &mut buffers[0]));
        timing.mark(3);
        // UI 落后时只投递一次唤醒；每个表格取最新完整帧，绝不逐帧追赶历史位置。
        {
            let mut frames = ready.lock().unwrap();
            let wake = frames.is_empty();
            frames.insert(id, Ready { generation, input, result, timing });
            if !wake { continue; }
        }
        let ready = ready.clone();
        if slint::invoke_from_event_loop(move || {
            let frames = std::mem::take(&mut *ready.lock().unwrap());
            for (id, Ready { generation, input, mut result, timing }) in frames {
                let details = result.as_mut().ok().and_then(|f| f.details.take());
                let frame = match result {
                    Ok(f) => f.into(),
                    Err(e) => TableFrame {
                        error: format!("表格绘制失败：{e}").into(),
                        ..Default::default()
                    },
                };
                if publish(id, generation, frame, input, details) { timing.published(); }
            }
        }).is_err() { break; }
    }
}

pub(super) struct Queue {
    pending: Arc<Mutex<BTreeMap<u64, Job>>>,
    wake: mpsc::SyncSender<()>,
}

impl Queue {
    pub fn start() -> Self {
        let pending = Arc::new(Mutex::new(BTreeMap::<u64, Job>::new()));
        let jobs = pending.clone();
        let (wake, signal) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let mut atlas = icons::Atlas::default();
            let mut device = None;
            let (tx, rx) = mpsc::sync_channel(0);
            std::thread::spawn(move || receive_frames(rx));
            while signal.recv().is_ok() {
                let batch = std::mem::take(&mut *jobs.lock().unwrap());
                for (id, mut job) in batch {
                    job.timing.mark(1);
                    let table = device.get_or_insert_with(|| -> Result<PixelTable, String> {
                        tokio::runtime::Builder::new_current_thread()
                            .build()
                            .map_err(|e| e.to_string())?
                            .block_on(PixelTable::new())
                    });
                    let result = match table {
                        Ok(table) => job.paint(table, &mut atlas),
                        Err(e) => Err(e.clone()),
                    };
                    job.timing.mark(2);
                    let frame = Submitted { id, generation: job.generation, input: job.input, result, timing: job.timing };
                    if tx.send(frame).is_err() { return; }
                }
            }
        });
        Self { pending, wake }
    }

    pub fn push(&self, job: Job) {
        self.pending.lock().unwrap().insert(job.id, job);
        let _ = self.wake.try_send(());
    }
}
