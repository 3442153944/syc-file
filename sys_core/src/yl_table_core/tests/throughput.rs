//! 回放整格滚动和跨屏跳转。计时不含像素回读、浏览器通信和显示刷新等待。
use super::super::{Grid, Platform, TableRenderer};
use std::time::{Duration, Instant};

#[test]
#[ignore = "需要本机 GPU，建议使用 release 构建"]
fn scroll_throughput() {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            let instance = wgpu::Instance::default();
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            let (device, queue) = adapter.request_device(&Default::default()).await.unwrap();
            println!("适配器 {}", adapter.get_info().name);
            let fonts = super::super::FontLibrary::new().into_system();
            let mut table = TableRenderer::new(
                device.clone(),
                queue,
                fonts,
                Platform::Desktop,
                [1815, 1040],
                [165, 40],
            )
            .unwrap();
            let mut grid = Grid::new(10000, 100, 165, 40).unwrap();
            for (mode, step, split) in [("平移原版",4,false),("平移复用",4,true),("跨屏原版",73,false),("跨屏复用",73,true)] {
                let mut misses=0;
                let mut cpu = Vec::new();
                let mut submit = Vec::new();
                for i in 0..120 {
                    let y = i * step * 40;
                    let start = Instant::now();
                    grid.scroll_to(0, y, 1815, 1040);
                    grid.paint_labels(&mut table,split,|r,c|Ok::<_,()>(super::super::demo::value(r,c,17))).unwrap();
                    let prepared = Instant::now();
                    table.render(Duration::from_millis((y + 1).into())).unwrap();
                    let end = Instant::now();
                    if i >= 20 {
                        misses+=table.layout_misses();
                        cpu.push((prepared - start).as_micros());
                        submit.push((end - prepared).as_micros());
                    }
                    // 每帧完成后再计下一帧，避免命令堆积触发队列反压，污染 CPU 计时。
                    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                }
                cpu.sort_unstable();
                submit.sort_unstable();
                println!(
                    "{mode} 100 帧新建排版 {misses} 次，数据与网格 p50/p95 = {}/{} us，排版与提交 = {}/{} us",
                    cpu[49], cpu[94], submit[49], submit[94]
                );
            }
        });
}
