//! 滚动预测以实际物理像素为单位。这里不依赖浏览器的计时器或图像对象，
//! 原生宿主和 WASM 使用同一套预测、版本检查和跨屏跳转规则。
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[derive(Clone, Copy)]
struct Axis {
    total: u32,
    cell: u32,
    span: u32,
    pad: u32,
    velocity: f64,
}

impl Axis {
    fn new(count: u32, cell: u32, span: u32, pad: u32) -> Result<Self, String> {
        let total = count.checked_mul(cell).ok_or("表格尺寸溢出")?;
        if total == 0 || span == 0 || pad > (u32::MAX - span) / 2 {
            return Err("缓存尺寸无效".into());
        }
        Ok(Self {
            total,
            cell,
            span,
            pad,
            velocity: 0.,
        })
    }

    fn sample(&mut self, delta: f64, dt: f64) {
        let v = if dt > 0. && dt < 90. { delta / dt } else { 0. };
        // 反向或停止时清空旧方向的惯性，连续移动时平滑触摸采样抖动。
        self.velocity = if self.velocity * v > 0. {
            self.velocity * 0.35 + v * 0.65
        } else {
            v
        };
    }

    /// 平滑移动的终点由滑块给出，不需要从停顿后的第一帧重新猜方向。
    /// 在当前视口仍完整可见的前提下，尽量把缓存余量留在前进一侧。
    fn towards(self, pos: u32, goal: u32, old: Option<u32>) -> u32 {
        let span = 2 * self.pad;
        let end = self.total.saturating_sub(self.span + span);
        if let Some(start) = old {
            let far = start.saturating_add(span);
            if pos >= start
                && pos <= far
                && ((goal >= start && goal <= far)
                    || (goal > far && far - pos >= self.pad)
                    || (goal < start && pos - start >= self.pad))
            {
                return start;
            }
        }
        let low = pos
            .saturating_sub(span)
            .div_ceil(self.cell)
            .saturating_mul(self.cell);
        let high = pos / self.cell * self.cell;
        let ideal = goal.saturating_sub(self.pad) / self.cell * self.cell;
        ideal.clamp(low.min(high), high).min(end)
    }

    fn origin(self, pos: u32, old: Option<u32>, latency: f64) -> u32 {
        let cell = self.cell as f64;
        let pad = self.pad as f64;
        let end = self.total.saturating_sub(self.span + 2 * self.pad);
        let limit = (pad - cell / 2.).max(0.);
        let ahead = ((self.velocity * latency).clamp(-limit, limit) / cell).round() * cell;
        let predicted = pos as f64 + ahead;
        let covers = |start: u32| start <= pos && pos - start <= 2 * self.pad;
        if let Some(start) = old {
            let d = predicted - start as f64;
            if covers(start) && (start == 0 || d >= pad / 2.) && (start == end || d <= pad * 1.5) {
                return start;
            }
        }
        // 预测失误不能让当前视口落在缓冲区外。靠近表尾时允许最后一格被裁剪。
        let align = |p: f64| (((p - pad) / cell).round() * cell).clamp(0., end as f64) as u32;
        let next = align(predicted);
        if covers(next) {
            next
        } else {
            align(pos as f64)
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Frame {
    origin: [u32; 2],
    // 滑块跨屏跳转时只为视口和一圈边缘排版，不能把整张纹理都算成有效内容。
    coverage: Option<[u32; 4]>,
    selection: [u32; 4],
    version: u32,
    progress: u32,
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct FrameQueue {
    axes: [Axis; 2],
    last: Option<([u32; 2], f64)>,
    latency: f64,
    current: Option<Frame>,
    pending: Option<Frame>,
    // 仅登记宿主确实保留的直绘画布。槽位一旦交给后台写入就不能再用于回拖。
    slots: [Option<Frame>; 3],
    hint: Option<[u32; 2]>,
    pending_goal: Option<[u32; 2]>,
    version: u32,
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl FrameQueue {
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen(constructor))]
    pub fn new(
        width: u32,
        height: u32,
        rows: u32,
        cols: u32,
        w: u32,
        h: u32,
        px: u32,
        py: u32,
    ) -> Result<Self, String> {
        Ok(Self {
            axes: [
                Axis::new(cols, w, width, px)?,
                Axis::new(rows, h, height, py)?,
            ],
            last: None,
            latency: 32.,
            current: None,
            pending: None,
            slots: [None; 3],
            hint: None,
            pending_goal: None,
            version: 0,
        })
    }

    /// 只更新表格内容的像素范围。已有在途任务按版本淘汰，继续复用 GPU 画布和字库。
    pub fn resize_content(&mut self, width: u32, height: u32) {
        for (axis, total) in self.axes.iter_mut().zip([width, height]) {
            axis.total = total.max(1);
            axis.cell = 1;
            axis.velocity = 0.;
        }
        self.last = None;
        self.hint = None;
        self.changed();
    }
    pub fn changed(&mut self) {
        self.slots.fill(None);
        self.version = self.version.wrapping_add(1)
    }
    pub fn reset(&mut self) {
        self.hint = None;
        self.pending_goal = None;
        self.slots.fill(None);
        self.pending = None;
        self.current = None;
        self.last = None
    }
    pub fn covers(&self, x: u32, y: u32, width: u32, height: u32) -> bool {
        self.current
            .is_some_and(|frame| self.contains(frame, [x, y], [width, height]))
    }

    pub fn begin_write(&mut self, slot: usize) {
        if let Some(entry) = self.slots.get_mut(slot) {
            *entry = None
        }
    }

    /// 全部分区成功提交同一个输出槽后才允许复用。位图传输模式不登记。
    pub fn remember(&mut self, slot: usize) {
        if let Some(entry) = self.slots.get_mut(slot) {
            *entry = self.current
        }
    }

    /// 返回可直接展示的槽号和物理原点。编辑版本、选区、动态内容和覆盖范围
    /// 都必须一致。后台仍可继续写另一个槽，过期结果按 complete 的规则释放。
    pub fn restore(
        &mut self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        selection: &[u32],
        progress: u32,
    ) -> Vec<u32> {
        for (index, slot) in self.slots.iter().enumerate() {
            let Some(frame) = *slot else { continue };
            if frame.version == self.version
                && frame.selection == selection
                && frame.progress == progress
                && self.contains(frame, [x, y], [width, height])
            {
                self.current = Some(frame);
                self.last = None;
                return vec![index as u32, frame.origin[0], frame.origin[1]];
            }
        }
        vec![]
    }

    /// 仅下一次请求使用该平滑目标，滚轮、触摸板等连续输入仍按实测速度预测。
    pub fn aim_at(&mut self, x: u32, y: u32) {
        self.hint = Some([x, y])
    }

    /// 每个请求都产生完整的缓冲画面。跨屏时清空速度预测，不再为同一位置
    /// 先排版可见部分再补第二帧。没有内容变化时返回空数组。
    pub fn request(
        &mut self,
        x: u32,
        y: u32,
        selection: &[u32],
        progress: u32,
        now: f64,
        predict: bool,
    ) -> Vec<u32> {
        let pos = [x, y];
        let goal = self.hint.take();
        let (last, t) = self.last.unwrap_or((pos, now));
        self.last = Some((pos, now));
        let jump = (0..2).any(|i| pos[i].abs_diff(last[i]) > self.axes[i].pad / 2);
        for i in 0..2 {
            self.axes[i].sample(
                pos[i] as f64 - last[i] as f64,
                if predict && !jump { now - t } else { 0. },
            );
        }
        if self.pending.is_some() {
            return vec![];
        }
        let origin = std::array::from_fn(|i| {
            if let Some(target) = goal {
                if target[i] != pos[i] {
                    return self.axes[i].towards(
                        pos[i],
                        target[i],
                        self.current.map(|f| f.origin[i]),
                    );
                }
            }
            // 后台返回会唤醒页面。如果位置未变且当前缓存仍能覆盖视口，
            // 不因速度清零而重新居中，否则一次滚动结束会白画一张完整纹理。
            if let Some(frame) = self.current {
                let start = frame.origin[i];
                if pos[i] == last[i] && pos[i] >= start && pos[i] - start <= 2 * self.axes[i].pad {
                    return start;
                }
            }
            self.axes[i].origin(pos[i], self.current.map(|f| f.origin[i]), self.latency)
        });
        let frame = Frame {
            origin,
            coverage: None,
            selection: selection.try_into().unwrap_or_default(),
            progress,
            version: self.version,
        };
        if let Some(current) = self.current {
            let size = std::array::from_fn(|i| {
                self.axes[i]
                    .span
                    .min(self.axes[i].total.saturating_sub(pos[i]))
            });
            if (Frame {
                coverage: None,
                ..current
            }) == frame
                && self.contains(current, pos, size)
            {
                return vec![];
            }
        }
        self.pending_goal = goal;
        self.pending = Some(frame);
        origin.to_vec()
    }

    /// 浏览器滚动条的一个像素可能对应数十行。大跳转时跳过远离目标的
    /// 外围文字，仍一次画完可见区域，停止时无需追加第二个任务。
    pub fn seek_bounds(&mut self) -> Vec<u32> {
        let (Some(frame), Some((pos, _))) = (&mut self.pending, self.last) else {
            return vec![];
        };
        let mut bounds = [0; 4];
        for i in 0..2 {
            let axis = self.axes[i];
            let start = frame.origin[i];
            let end = start.saturating_add(axis.span + 2 * axis.pad);
            // 只留一格会导致恢复移动时连续缺图。沿目标方向多画已知需要的行列。
            let target = self.pending_goal.unwrap_or(pos)[i];
            bounds[i] = pos[i].min(target).saturating_sub(axis.cell).max(start);
            bounds[i + 2] = pos[i]
                .max(target)
                .saturating_add(axis.span)
                .saturating_add(axis.cell)
                .min(end);
        }
        frame.coverage = Some(bounds);
        bounds.to_vec()
    }

    /// 当滚动条的目标比后台计算移动得更快时，允许使用较新的完整采样画面。
    /// 若当前位置已有可用画面，远处返回的过期结果不能覆盖它。编辑版本始终严格校验。
    pub fn complete(
        &mut self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        ms: f64,
        follow: bool,
    ) -> bool {
        let Some(frame) = self.pending.take() else {
            return false;
        };
        if ms > 0. {
            self.latency = (self.latency * 0.7 + ms * 0.3).min(80.)
        }
        if self.version != frame.version
            || (!self.contains(frame, [x, y], [width, height])
                && (!follow || self.covers(x, y, width, height)))
        {
            return false;
        }
        self.current = Some(frame);
        true
    }
}

impl FrameQueue {
    fn contains(&self, frame: Frame, pos: [u32; 2], size: [u32; 2]) -> bool {
        (0..2).all(|i| {
            if let Some(bounds) = frame.coverage {
                return pos[i] >= bounds[i] && pos[i].saturating_add(size[i]) <= bounds[i + 2];
            }
            let start = frame.origin[i];
            let end = start.saturating_add(self.axes[i].span + 2 * self.axes[i].pad);
            pos[i] >= start && pos[i].saturating_add(size[i]) <= end
        })
    }
}

/// 分区边界始终落在整行上。最后一个分区接收不能均分的余量。
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub fn row_bands(height: u32, h: u32, count: u32) -> Vec<u32> {
    if h == 0 || height < h {
        return vec![];
    }
    let count = count.clamp(1, (height / h).min(64));
    (0..=count)
        .map(|i| ((height / h) as u64 * i as u64 / count as u64) as u32 * h)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scrollbar_seek_clips_only_the_margin() {
        let mut q = FrameQueue::new(1200, 600, 10000, 100, 200, 50, 400, 300).unwrap();
        for (x, y) in [(0, 0), (0, 1001), (8400, 12345), (18800, 499400)] {
            assert_eq!(q.request(x, y, &[0; 4], 0, 0., false).len(), 2);
            let b = q.seek_bounds();
            assert!(b[0] <= x && b[1] <= y && b[2] >= x + 1200 && b[3] >= y + 600);
            assert!(q.complete(x, y, 1200, 600, 10., true));
            assert!(q.request(x, y, &[0; 4], 0, 8., true).is_empty());
            assert!(!q.covers(x, y + 51, 1200, 600));
        }
        assert_eq!(q.request(18800, 499300, &[0; 4], 0, 15., false).len(), 2);
    }
    #[test]
    fn restoring_only_valid_planes() {
        let mut q = FrameQueue::new(1200, 600, 10000, 100, 200, 50, 400, 300).unwrap();
        for (slot, y) in [0, 5000].into_iter().enumerate() {
            q.request(0, y, &[0; 4], 0, 0., false);
            assert!(q.complete(0, y, 1200, 600, 5., true));
            q.remember(slot);
        }
        assert!(q.restore(0, 0, 1200, 600, &[1; 4], 0).is_empty());
        assert!(q.restore(0, 0, 1200, 600, &[0; 4], 1).is_empty());
        assert_eq!(q.restore(0, 4, 1200, 600, &[0; 4], 0), [0, 0, 0]);
        q.begin_write(0);
        assert!(q.restore(0, 0, 1200, 600, &[0; 4], 0).is_empty());
        q.changed();
        assert!(q.restore(0, 5000, 1200, 600, &[0; 4], 0).is_empty());
    }
    #[test]
    fn returning_frame_does_not_trigger_recentering() {
        let mut queue = FrameQueue::new(1200, 600, 10000, 100, 200, 50, 400, 300).unwrap();
        for (index, y) in [1000, 1120, 250000].into_iter().enumerate() {
            let now = index as f64 * 20.;
            let plan = queue.request(0, y, &[0; 4], 0, now, true);
            assert_eq!(plan.len(), 2);
            assert!(queue.complete(0, y, 1200, 600, 32., true));
            assert!(queue.request(0, y, &[0; 4], 0, now + 8., true).is_empty());
        }
        queue.changed();
        assert_eq!(queue.request(0, 250000, &[0; 4], 0, 65., true).len(), 2);
    }
}
