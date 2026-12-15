# 云梯表格独立示例

在 `sys_core` 目录执行下列命令。首次构建需要 Rust、Python 3 和与锁文件匹配的 wasm-bindgen CLI，回归测试另需 Node.js。

```powershell
rustup toolchain install 1.100.1 --profile minimal --target wasm32-unknown-unknown
cargo +1.100.1 install wasm-bindgen-cli --version 0.2.130 --locked
python src/yl_table_core/demo/build.py
```

打开 `src/yl_table_core/target/` 下任一 HTML。每个文件都包含三个示例、WASM、脚本、字体和许可，可单独复制。修改源码后重新运行构建脚本。若浏览器限制本地文件的 Worker 或剪贴板，可运行下列命令，在本机访问 [表单录入](http://127.0.0.1:8080/yl-form.html)。

```powershell
python -m http.server 8080 --bind 127.0.0.1 --directory src/yl_table_core/target
```

## 试用路线

切换场景、平台、字体、后端或呈现方式会重新加载页面，临时编辑会丢失。切换场景时保留查询参数中的渲染设置。

| 默认入口 | 操作 | 预期结果 |
| --- | --- | --- |
| `yl-form.html` 表单录入 | 点击「数量与单位」，输入 20 后按 Enter，再按 Ctrl + Z | 数量更新，底部合计随之变化，撤销后两者恢复。单位只参与展示 |
| 表单录入 | 选择「外部合计示例」，修改数量 | 模拟跨页总量保持 12,800 件。切回「表内合计」恢复求和。选择左右合计时按行计算 |
| 表单录入 | 按初始顺序点击「校验全表」，补齐第 50 行数量并按 Enter | 自动定位到第 100 行空名称。第 2 行只读，第 3 行数量禁用 |
| 表单录入 | 打开分组列表、搜索标签、试用日期与时间 | 分组支持滚动浏览 5000 个选项，标签最多选 3 项，时间滚轮可点击或拖动 |
| `yl-layout.html` 布局与子表 | 拖动子表头边界，再拖动第 5 行下边界 | 对应子列和父表头宽度联动，行高单独变化。可切换换行和省略，悬停查看截断内容 |
| 布局与子表 | 展开首行下方明细，点击「格内子表」 | 两处子表可以分别收起和展开，可在子表内操作 |
| `yl-table.html` 百万格滚动 | 点击「跳至第 9500 行」，拖动横纵滚动条，再回到原点 | 查看呈现 FPS、补图耗时，停止更新后观察空闲保帧次数 |

## 验证与排查

- 展开「渲染设置与性能指标」，先选自动后端，再选软件绘制进行对照。也可以直接打开 `yl-table.html?scene=form&backend=cpu`。软件路径依赖 Worker 和 OffscreenCanvas 2D，字体排版可能与 WebGPU 有差异。
- 桌面帧率上限填 0 表示不限帧。移动策略最高 120 FPS。实际帧率受设备和浏览器调度影响，静止后保留最后一帧。
- 生成页面后运行下列命令。第一条检查启动脚本语法并逐个运行 JS/WASM 测试，使用模拟浏览器环境。第二条包含原生图形适配器和吞吐测试，需在有对应驱动的机器上运行。两者都无法验证手机实际帧率。

```powershell
python src/yl_table_core/tests/run.py
cargo +1.100.1 test --locked --lib --features yl_table_demo yl_table_core -- --include-ignored --test-threads=1 --nocapture
```

业务接入请参阅[核心模块说明](../README.md)。示例导航和预设数据由演示页管理，业务配置传入自定义列时隐藏场景切换和快捷示例。
