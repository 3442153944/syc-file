//! 只在内存中渲染登录页和首页，不启动原生窗口、网络服务或登录请求。
use crate::*;
use slint::ComponentHandle;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PlatformError, WindowAdapter};
use std::{rc::Rc, time::Duration};

type Event = Box<dyn FnOnce() + Send>;
struct Proxy(std::sync::mpsc::Sender<Event>);
impl slint::platform::EventLoopProxy for Proxy {
    fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
        Ok(())
    }
    fn invoke_from_event_loop(&self, event: Event) -> Result<(), slint::EventLoopError> {
        self.0
            .send(event)
            .map_err(|_| slint::EventLoopError::EventLoopTerminated)
    }
}

struct Offscreen(Rc<MinimalSoftwareWindow>, std::sync::mpsc::Sender<Event>);

fn setup(window: &Rc<MinimalSoftwareWindow>) -> std::sync::mpsc::Receiver<Event> {
    let (tx, rx) = std::sync::mpsc::channel();
    slint::platform::set_platform(Box::new(Offscreen(window.clone(), tx))).unwrap();
    rx
}

// 通过真实滚轮事件驱动可见行变化，复用同一块像素缓冲，统计输入到绘制结束的耗时。
#[test]
#[ignore = "手动测量软件渲染耗时"]
fn scroll_frames() {
    use slint::platform::WindowEvent;
    let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
    let events = setup(&window);
    let ui = AppWindow::new().unwrap();
    branding::install(&ui);
    table::install(&ui);
    window.set_size(slint::PhysicalSize::new(1250, 760));
    ui.set_library(true);
    ui.set_page("List".into());
    ui.set_logged_in(true);
    let b = ui.global::<LibraryBridge>();
    b.set_mode("files".into());
    b.set_columns(model(vec![
        "文件名称".into(),
        "类型".into(),
        "大小".into(),
        "修改时间".into(),
    ]));
    b.set_widths(model(vec![270, 100, 130, 200]));
    b.set_file_icons(model(vec!["image".into(); 1000]));
    b.set_rows(table::rows(
        (0..1000)
            .map(|i| {
                vec![
                    format!("示例图像-{i}.png"),
                    "png".into(),
                    "123 KB".into(),
                    "2026-12-20 08:30:00".into(),
                ]
            })
            .collect(),
    ));
    let mut pixels = vec![slint::Rgb8Pixel::default(); 1250 * 760];
    let mut times = vec![];
    let mut draw_times = vec![];
    let mut last = vec![];
    let mut changed = 0;
    slint::platform::update_timers_and_animations();
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut pixels, 1250);
    });
    let mut previous = -1.;
    for i in 0..28 {
        let start = std::time::Instant::now();
        let mut draw_time = Duration::ZERO;
        window.dispatch_event(WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(410., 410.),
            delta_x: 0.,
            delta_y: -36.,
        });
        loop {
            slint::platform::update_timers_and_animations();
            for event in events.try_iter() {
                event();
            }
            window.draw_if_needed(|renderer| {
                let now = std::time::Instant::now();
                renderer.render(&mut pixels, 1250);
                draw_time += now.elapsed();
            });
            if let Some(frame) = table::latest_frame() {
                assert!(frame.error.is_empty(), "{}", frame.error);
                if frame.top > previous && frame.pixels.size().width > 0 {
                    previous = frame.top;
                    break;
                }
            }
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "等待第 {i} 帧超时，上一帧偏移 {previous}"
            );
            if let Ok(event) = events.recv_timeout(Duration::from_millis(2)) {
                event();
            }
        }
        if i >= 4 {
            times.push(start.elapsed().as_micros());
            draw_times.push(draw_time.as_micros());
            let sample = &pixels[340 * 1250..400 * 1250];
            if sample != last.as_slice() {
                changed += 1;
            }
            last = sample.to_vec();
        }
    }
    times.sort_unstable();
    draw_times.sort_unstable();
    eprintln!("Slint 合成中位 {} µs", draw_times[12]);
    eprintln!(
        "滚动：中位 {} µs，P95 {} µs，变化 {changed}/24",
        times[12], times[22]
    );
    assert!(changed > 20);
}

impl Platform for Offscreen {
    fn new_event_loop_proxy(&self) -> Option<Box<dyn slint::platform::EventLoopProxy>> {
        Some(Box::new(Proxy(self.1.clone())))
    }
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

#[test]
fn login_to_dashboard() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let _events = setup(&window);
    let ui = AppWindow::new().unwrap();
    branding::install(&ui);
    table::install(&ui);
    window.set_size(slint::PhysicalSize::new(1250, 760));
    let draw = || {
        slint::platform::update_timers_and_animations();
        let mut pixels = vec![slint::Rgb8Pixel::default(); 1250 * 760];
        window.request_redraw();
        assert!(window.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, 1250);
        }));
    };
    draw();
    ui.set_username("test".into());
    ui.set_initials("T".into());
    ui.set_menus(model(vec![Group {
        title: "首页".into(),
        direct: "Dashboard".into(),
        items: Default::default(),
    }]));
    ui.set_logged_in(true);
    ui.set_selected_group(0);
    ui.set_page("Dashboard".into());
    dashboard::reset(&ui);
    draw();
    let overview = ui.global::<Overview>();
    overview.set_cpu_trend(model(vec![0.2, 0.6, 0.1]));
    overview.set_memory_trend(model(vec![0.7; 60]));
    overview.set_activity(table::rows(vec![vec!["示例".into(); 5]]));
    draw();

    // 模拟登录后异步到达的原图，直接检查导航栏实际像素是否替换首字母。
    let mut avatar = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(300, 200);
    avatar
        .make_mut_slice()
        .fill(slint::Rgba8Pixel::new(255, 0, 255, 255));
    ui.set_avatar(slint::Image::from_rgba8(avatar));
    let mut pixels = vec![slint::Rgb8Pixel::default(); 1250 * 760];
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut pixels, 1250);
    });
    assert!(
        pixels[..1250 * 60]
            .iter()
            .filter(|p| p.r > 245 && p.g < 10 && p.b > 245)
            .count()
            > 300
    );
    ui.set_page("System".into());
    let b = ui.global::<PanelsBridge>();
    b.set_current("CpuHistory".into());
    panels::system::publish(
        &ui,
        &serde_json::json!({
            "cpu":{"used_percent":27.0, "cores":28, "per_core":vec![22; 28]},
            "memory":{"used_percent":48.0, "total":10000, "used":4800},
            "host":{"hostname":"test","uptime_seconds":4567,"procs":100},
            "disks":[{"path":"C:","used_percent":88.0}]
        }),
    );
    let points = (0..300)
        .map(|i| {
            serde_json::json!({
                "t":1704067200+i*60, "cpu":i%70, "mem":45+i%20
            })
        })
        .collect::<Vec<_>>();
    panels::plot::show(&ui, &points, true);
    draw();
    b.set_current("Processes".into());
    let history = (0..10)
        .map(|i| {
            serde_json::json!({
                "t":1704067200+i*60, "cpu":25+i, "mem":40,
                "rows":[
                    {"name":"one","cpu_percent":20+i,"mem_percent":12},
                    {"name":"two","cpu_percent":5,"mem_percent":28}
                ]
            })
        })
        .collect::<Vec<_>>();
    panels::plot::show(&ui, &history, true);
    let system = ui.global::<SystemBridge>();
    use slint::Model;
    assert_eq!(system.get_cpu_layers().row_count(), 2);
    assert_eq!(system.get_memory_layers().row_count(), 2);
    system.invoke_pick_snapshot(3);
    assert_eq!(b.get_rows().row_count(), 2);
    assert!(!system.get_snapshot().is_empty());
    draw();
    window.set_size(slint::PhysicalSize::new(540, 1080));
    let mut portrait = vec![slint::Rgb8Pixel::default(); 540 * 1080];
    window.draw_if_needed(|renderer| {
        renderer.render(&mut portrait, 540);
    });
}
