//! 本测试只在显式请求时使用本机图形适配器，普通单元测试不依赖 GPU。
use super::super::{Cell, Decision, Grid, Platform, TableRenderer};
use std::time::Duration;

#[test]
#[ignore = "需要可用的原生图形适配器"]
fn verify_cached_pixels() {
    verify_adapter(false);
}

#[test]
#[ignore = "显式验证系统软件适配器"]
fn software_adapter() {
    verify_adapter(true);
}

// 软件驱动与硬件驱动执行同一组绘制和像素回读，便于发现后端差异。
fn verify_adapter(software: bool) {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            let instance = wgpu::Instance::default();
            let (adapter,device,queue)=if software {
                let Ok(adapter)=instance.request_adapter(&wgpu::RequestAdapterOptions{force_fallback_adapter:true,..Default::default()}).await else{
                    println!("系统未提供软件适配器，跳过原生软件像素回读");
                    return
                };
                let(device,queue)=adapter.request_device(&Default::default()).await.unwrap();
                (adapter,device,queue)
            }else{
                super::super::request_table_device(&instance,None).await.expect("找不到可用图形设备")
            };
            let info = adapter.get_info();
            println!("图形适配器 {} {:?} {:?}", info.name, info.backend,info.device_type);

            let fonts = super::super::FontLibrary::new().into_system();
            let mut table = TableRenderer::new(
                device.clone(),
                queue.clone(),
                fonts,
                Platform::Mobile,
                [128, 40],
                [64, 40],
            )
            .unwrap();

            // 在独立纹理上执行与网页一致的合成步骤。像素回读只用于断言，不进入正常绘制路径。
            let output = device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: 128,
                    height: 40,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: TableRenderer::FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let blit = wgpu::util::TextureBlitter::new(&device, TableRenderer::FORMAT);
            let snapshot = |table: &TableRenderer| {
                let bytes = device.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size: 512 * 40,
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let mut encoder = device.create_command_encoder(&Default::default());
                blit.copy(
                    &device,
                    &mut encoder,
                    table.view(),
                    &output.create_view(&Default::default()),
                );
                encoder.copy_texture_to_buffer(
                    output.as_image_copy(),
                    wgpu::TexelCopyBufferInfo {
                        buffer: &bytes,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(512),
                            rows_per_image: None,
                        },
                    },
                    output.size(),
                );
                queue.submit([encoder.finish()]);
                let slice = bytes.slice(..);
                slice.map_async(wgpu::MapMode::Read, |r| r.unwrap());
                device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                let result = slice
                    .get_mapped_range()
                    .expect("无法读取已映射的 GPU 像素缓冲区")
                    .to_vec();
                bytes.unmap();
                result
            };
            let cell = |s: &str| Cell {
                text: s.into(),
                background: [20, 34, 54],
            };
            assert!(table.set_cell(0, 0, cell("文件")));
            assert!(table.set_cell(0, 1, cell("完成")));
            assert_eq!(table.render(Duration::ZERO).unwrap(), Decision::Redraw);
            let first = snapshot(&table);
            assert!(!table.set_cell(0, 1, cell("完成")));
            assert!(!table.set_cell(1, 0, cell("文档")));
            assert_eq!(
                table.render(Duration::from_secs(1)).unwrap(),
                Decision::Reuse
            );
            table.set_cell(0, 0, cell("1"));
            table.set_cell(0, 0, cell(""));
            assert_eq!(table.pending_cells(), 1);
            assert_eq!(
                table.render(Duration::from_secs(1)).unwrap(),
                Decision::Redraw
            );
            let second = snapshot(&table);
            assert_ne!(first, second);
            // 清空左格后，旧字形必须完全消失，右格连同其中文文字应逐字节保持不变。
            for (row, (a, b)) in first
                .chunks_exact(512)
                .zip(second.chunks_exact(512))
                .enumerate()
            {
                assert_eq!(&a[256..], &b[256..]);
                // 每格右侧和底部的一个像素属于网格线，检查其原样保留。
                assert_eq!(&a[252..256], &b[252..256]);
                if row == 39 {
                    assert_eq!(a, b);
                } else {
                    for p in b[..252].chunks_exact(4) {
                        assert_eq!(p, [20, 34, 54, 255], "第 {row} 行像素");
                    }
                }
            }
            assert!(second.chunks_exact(4).any(|p| p[0] > 120));
            // 横向、纵向和斜向分别移动不到一格，再跨整格。比较重叠区域的每个
            // 像素，可同时发现网格线残留、文字错位和首行首列被错误截断。
            let mut grid = Grid::new(10_000, 100, 64, 40).unwrap();
            let mut draw = |x, y, sec| {
                grid.scroll_to(x, y, 128, 40);
                grid.paint(&mut table, |r, c| Ok::<_, ()>(format!("文{r}{c}")))
                    .unwrap();
                assert!(table.pending_cells() <= 6);
                assert_eq!(
                    table.render(Duration::from_secs(sec)).unwrap(),
                    Decision::Redraw
                );
                snapshot(&table)
            };
            let origin = draw(0, 0, 2);
            for (i, (x, y)) in [(19, 0), (0, 13), (19, 13), (65, 0)]
                .into_iter()
                .enumerate()
            {
                let pixels = draw(x, y, 3 + i as u64);
                for row in 0..40 - y as usize {
                    let old = (row + y as usize) * 512 + x as usize * 4;
                    let len = 512 - x as usize * 4;
                    assert_eq!(
                        &pixels[row * 512..row * 512 + len],
                        &origin[old..old + len],
                        "偏移 ({x},{y})，像素行 {row}"
                    );
                }
            }
            assert_eq!(origin, draw(0, 0, 7));
            // 在同一张纹理、同一字体上逐像素比较整段排版与数字复用。
            for (n, text) in ["00123", "123 MB", "R12 · C1", "文档 123.pdf", "19.83%"]
                .iter()
                .enumerate()
            {
                let time = 10 + n as u64 * 2;
                table.set_cell(0, 0, cell(text));
                table.render(Duration::from_secs(time)).unwrap();
                let expected = snapshot(&table);
                table.set_label(0, 0, cell(text), true);
                table.render(Duration::from_secs(time + 1)).unwrap();
                let actual = snapshot(&table);
                assert!(expected == actual, "数字复用改变了 {text} 的像素");
            }
            #[cfg(feature = "yl_table_demo")]
            {
                // 快拖预览只排版左格。补齐右格时应只更新一个槽位，左格的像素必须保持一致。
                grid.paint_demo(&mut table, 17, &[0, 0, 64, 40]).unwrap();
                table.render(Duration::from_secs(30)).unwrap();
                let preview = snapshot(&table);
                grid.paint_demo(&mut table, 17, &[]).unwrap();
                assert_eq!(table.pending_cells(), 1);
                table.render(Duration::from_secs(31)).unwrap();
                let full = snapshot(&table);
                assert_ne!(preview, full);
                for (a, b) in preview.chunks_exact(512).zip(full.chunks_exact(512)) {
                    assert_eq!(&a[..256], &b[..256]);
                }
            }
            // 只改变控件状态，背景和文本相同。比较两端像素，验证滑块实际换边。
            let mut control_pixels = |kind, time| {
                table.set_controlled(0, 0, cell(""), false, kind);
                table.render(Duration::from_secs(time)).unwrap();
                snapshot(&table)
            };
            let off = control_pixels(2, 32);
            let on = control_pixels(3, 33);
            let number = control_pixels(1, 34);
            let mid = control_pixels(68, 35);
            let pixel = |x: usize| 20 * 512 + x * 4;
            assert!(
                mid[pixel(32)] > 220 && mid[pixel(22)] < 180 && mid[pixel(42)] < 180,
                "过渡帧的滑块应在轨道中央"
            );
            assert!(off[pixel(22)] > 220 && on[pixel(22)] < 100);
            assert!(off[pixel(42)] < 180 && on[pixel(42)] > 220);
            assert!(number
                .chunks_exact(512)
                .take(16)
                .skip(5)
                .any(|line| line[45 * 4..56 * 4].chunks_exact(4).any(|p| p[1] > 200)));
            // 图标区域左右两边和上下两枚箭头均应镜像，边缘须存在部分覆盖的像素。
            let mut shades=std::collections::BTreeSet::new();
            for y in 4..16{
                for x in 44..56{
                    let at=|x:usize,y:usize|number[y*512+x*4+1];
                    assert_eq!(at(x,y),at(x,39-y));
                    assert_eq!(at(x,y),at(99-x,y));
                    shades.insert(at(x,y));
                }
            }
            assert!(shades.len()>3);
            assert!(number[pixel(22) + 1] < 200, "静止状态不绘制清空按钮");
            // 在同一屏幕槽位滚动和清除错误，确认标色跟随数据行，星号颜色不污染正文。
            let mut grid = Grid::new(4, 2, 64, 40).unwrap();
            grid.select(3, 1, false);
            grid.set_control(0, 0, 7);
            grid.edit(0, 0, "* A".into());
            grid.set_error(1, 0, Some(0xdc2626));
            let mut frame = |grid: &mut Grid, y, t| {
                grid.scroll_to(0, y, 128, 40);
                grid.paint(&mut table, |_, _| Ok::<_, ()>(String::new()))
                    .unwrap();
                table.render(Duration::from_secs(t)).unwrap();
                snapshot(&table)
            };
            let header = frame(&mut grid, 0, 36);
            assert!(header.chunks_exact(512).any(|row| row[..16 * 4]
                .chunks_exact(4)
                .any(|p| p[0] > 170 && p[1] < 140)));
            assert!(header.chunks_exact(512).all(|row| row[16 * 4..]
                .chunks_exact(4)
                .all(|p| p[0] as i16 - (p[1] as i16) < 50)));
            let invalid = frame(&mut grid, 40, 37);
            assert_eq!(&invalid[..4], &[255, 255, 255, 255]);
            assert_eq!(&invalid[pixel(3)..pixel(4)], &[220, 38, 38, 255]);
            assert_eq!(&invalid[pixel(32)..pixel(33)], &[255, 255, 255, 255]);
            assert_eq!(&invalid[256..260], &[255, 255, 255, 255]);
            let even = frame(&mut grid, 80, 38);
            assert_eq!(&even[..4], &[247, 249, 252, 255]);
            grid.set_error(1, 0, Some(0x8055dd));
            assert_eq!(
                &frame(&mut grid, 40, 39)[pixel(3)..pixel(4)],
                &[128, 85, 221, 255]
            );
            grid.set_error(1, 0, None);
            assert_eq!(&frame(&mut grid, 40, 40)[..4], &[255, 255, 255, 255]);
            grid.set_layout(r##"{"borderColor":"#405060","borderWidth":2,"focusColor":"#009966","gap":4,"radius":0,"columnWidths":{"0":77},"rowHeights":{"1":45}}"##,1.).unwrap();
            grid.select(1,0,false);
            let sized=frame(&mut grid,40,41);
            assert_eq!(&sized[pixel(75)..pixel(77)], &[64,80,96,255,64,80,96,255]);
            assert_eq!(&sized[pixel(4)..pixel(5)], &[0,153,102,255]);
            assert_eq!(&sized[pixel(32)..pixel(33)], &[255,255,255,255]);
            grid.set_layout(r##"{"border":false,"merges":[{"row":1,"col":0,"cols":2}]}"##,1.).unwrap();
            let merged=frame(&mut grid,40,42);
            assert_eq!(&merged[pixel(63)..pixel(64)], &[255,255,255,255]);
            grid.set_layout(r##"{"starColor":"#00aa00","stickyHeader":true,"rowHeights":{"0":20}}"##,1.).unwrap();
            let sticky=frame(&mut grid,50,43);
            assert!(sticky.chunks_exact(4).any(|p|p[1] as i16-p[0] as i16>50));
            // 只替换上箭头为实心图案，下箭头继续使用内置线条。
            grid.set_layout(r#"{"arrowMasks":[[4294967295,4294967295,4294967295,4294967295,4294967295,4294967295,4294967295,4294967295],[0,0,0,0,0,0,0,0]]}"#,1.).unwrap();
            grid.set_control(1,0,1);
            let arrows=frame(&mut grid,40,44);
            assert!(arrows[10*512+50*4]<120);
            assert!(arrows[30*512+50*4]>180);
            grid.set_layout(r##"{"headerGroups":[{"label":"组","col":0,"cols":2}],"headerHeights":{"0":20,"1":20},"borderColor":"#405060","borderWidth":1}"##,1.).unwrap();
            let group=frame(&mut grid,0,45);
            // 上层跨列标题内部无竖线，下层仍保留两列之间的边界。
            let line=[64,80,96,255];
            assert_ne!(&group[3*512+252..3*512+256], &line);
            assert_eq!(&group[19*512+4..19*512+8], &line);
            assert_eq!(&group[35*512+252..35*512+256], &line);
            // 以相同半透明遮罩验证混色，并在缩小行高、改变列宽后检查图标的实际跨度。
            let mask=vec![128u8;1024];
            let mut layout=serde_json::json!({"arrowAlpha":[mask,mask]});
            grid.set_layout(&layout.to_string(),1.).unwrap();
            let full=frame(&mut grid,40,46);
            let alpha=full[10*512+50*4];
            assert!((140..=165).contains(&alpha));
            layout["rowHeights"]=serde_json::json!({"1":32});
            layout["columnWidths"]=serde_json::json!({"0":80});
            grid.set_layout(&layout.to_string(),1.).unwrap();
            let small=frame(&mut grid,40,47);
            for x in 0..14{
                assert_eq!(small[8*512+(59+x)*4],alpha);
                assert_eq!(small[23*512+(59+x)*4],alpha);
            }
            // 直接验证右对齐和底部对齐使用实际字形宽度，与视口裁剪无关。
            grid.set_control(1,0,0);
            grid.edit(1,0,"A".into());
            grid.select(3,1,false);
            grid.set_layout(r#"{"align":"right","verticalAlign":"bottom","rowHeights":{"1":60}}"#,1.).unwrap();
            let aligned=frame(&mut grid,60,48);
            let dark=|x:usize| (5..35).any(|y|aligned[y*512+x*4]<120);
            assert!((39..55).any(dark));
            assert!(!(4..30).any(dark));
            grid.edit(1,0,"12345678".into());
            grid.set_layout("{}",1.).unwrap();
            let short=frame(&mut grid,40,49);
            assert_eq!(grid.edited(1,0).as_deref(),Some("12345678"));
            assert!(short.chunks_exact(512).any(|line|line[36*4..55*4].chunks_exact(4).any(|p|p[0]<160)));
            grid.set_layout(r#"{"wrap":true,"rowHeights":{"1":84}}"#,1.).unwrap();
            let multi=frame(&mut grid,40,50);
            assert_ne!(short,multi);
            assert!(table.overflow_cells().is_empty());
            // 滚过一整行后槽位为 0，但详情必须指向数据行 1。加宽后要撤销旧截断标记。
            for (t,config,expected) in [
                (51,"{}",vec![1,0]),
                (52,r#"{"columnWidths":{"0":120}}"#,vec![]),
            ]{
                grid.set_layout(config,1.).unwrap();
                grid.scroll_to(0,40,128,40);
                grid.paint(&mut table,|_,_|Ok::<_,()>(String::new())).unwrap();
                table.render(Duration::from_secs(t)).unwrap();
                assert_eq!(table.overflow_cells(),expected);
            }
            // 使用单像素纹理排除浏览器解码差异，检查前景图片、标签、背景图及渐变。
            table.set_render_images(1,&[18,90,200,255],&[1.]).unwrap();
            grid.set_layout("{}",1.).unwrap();
            grid.set_render(r##"{"table":{"background":{"from":"#000000","to":"#ffffff"}},"cells":[[1,0,{"image":1,"size":12,"text":""}],[1,1,{"text":"A","color":"#ffffff","tag":"#ff0000"}]]}"##,true).unwrap();
            grid.paint(&mut table,|_,_|Ok::<_,()>(String::new())).unwrap();
            table.render(Duration::from_secs(53)).unwrap();
            let styled=snapshot(&table);
            assert_eq!(&styled[pixel(14)..pixel(15)],&[18,90,200,255]);
            assert!(styled[4]<10 && styled[120*4]>220);
            assert!(styled[pixel(73)..pixel(100)].chunks_exact(4).any(|p|p[0]>245&&p[1]<10));
            assert_eq!(grid.edited(1,0).as_deref(),Some("12345678"));
            grid.set_render(r##"{"rows":{"1":{"background":"#00ff00"}},"columns":{"1":{"background":"#ffff00"}},"cells":[[1,0,{"background":{"image":1}}]]}"##,false).unwrap();
            grid.paint(&mut table,|_,_|Ok::<_,()>(String::new())).unwrap();
            table.render(Duration::from_secs(54)).unwrap();
            let bg=snapshot(&table);
            assert_eq!(&bg[..4],&[18,90,200,255]);
            assert_eq!(&bg[65*4..66*4],&[255,255,0,255]);
            assert!(grid.set_render(r##"{"cells":[[1,0,{"color":"bad"}]]}"##,true).is_err());
            // 子表独立绘制，横向移动时格内子表随父格滚动，下挂子表按视口宽度布局。
            grid.set_render("{}",true).unwrap();
            grid.set_layout(r##"{"subtables":[
              {"row":1,"weights":[1,1],"rowHeight":40,"data":[["",""]],"render":{"cells":[[0,0,{"background":"#125678"}],[0,1,{"tag":"#ef4444","progress":0.5,"takeover":true}]]}},
              {"row":2,"col":0,"weights":[1,1],"rowHeight":40,"data":[["",""]],"render":{"columns":{"1":{"background":"#421155"}}}}
            ]}"##,1.).unwrap();
            for (y,time) in [(80,55),(120,56)]{
                grid.scroll_to(0,y,128,40);
                grid.paint(&mut table,|_,_|Ok::<_,()>(String::new())).unwrap();
                table.render(Duration::from_secs(time)).unwrap();
                let nested=snapshot(&table);
                if y==80{
                    assert_eq!(&nested[pixel(10)..pixel(11)],&[18,86,120,255]);
                    assert_eq!(&nested[pixel(83)..pixel(84)],&[239,68,68,255]);
                    assert_ne!(&nested[pixel(108)..pixel(109)],&[239,68,68,255]);
                }else{
                    assert_eq!(&nested[pixel(48)..pixel(49)],&[66,17,85,255]);
                }
            }
            // 以同一行对比两种方向，并检查悬停时蓝色箭头仍处在独立展开栏内。
            let mut arrow=|expanded:bool,hover:u32,time:u64|{
                grid.set_layout(&format!(r#"{{"expandRows":{{"1":{expanded}}}}}"#),1.).unwrap();
                grid.scroll_to(20,40,128,40);
                grid.hover_expansion(hover);
                grid.paint(&mut table,|_,_|Ok::<_,()>(String::new())).unwrap();
                table.render(Duration::from_secs(time)).unwrap();
                let image=snapshot(&table);
                let mut dots=vec![];
                for y in 12..28{
                    for x in 12..28{
                        let i=y*512+x*4;
                        if image[i]<185{dots.push((x,y,image[i+2] as i32-image[i] as i32));}
                    }
                }
                dots
            };
            let right=arrow(false,0,57);
            let down=arrow(true,0,58);
            assert!(right.len()>5 && down.len()>5);
            assert!(right.iter().all(|&(x,y,_)|down.iter().any(|&(u,v,_)|x==v&&y==u)));
            assert!(arrow(true,1,59).iter().any(|p|p.2>100));
            // 两个后端均应画出单位，且不改变原有数据或相邻列的像素。
            grid.set_layout("{}",1.).unwrap();
            grid.scroll_to(0,40,128,40);
            grid.edit(1,0,"1".into());
            grid.set_render("{}",true).unwrap();
            let mut unit_frame=|suffix:&str,time|{
                grid.set_column_units(&serde_json::json!([suffix]).to_string()).unwrap();
                grid.paint(&mut table,|_,_|Ok::<_,()>(String::new())).unwrap();
                table.render(Duration::from_secs(time)).unwrap();
                snapshot(&table)
            };
            let plain=unit_frame("",60);
            let with_unit=unit_frame("kg",61);
            assert_ne!(plain,with_unit);
            assert!(plain.chunks_exact(512).zip(with_unit.chunks_exact(512)).all(|(a,b)|a[256..]==b[256..]));
            assert_eq!(grid.edited(1,0).as_deref(),Some("1"));
        });
}
