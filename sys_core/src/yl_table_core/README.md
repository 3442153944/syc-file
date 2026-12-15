# yl_table_core

本模块属于 `sys_core`，默认关闭。启用 `yl_table_core` feature 后，原生宿主可以通过 `sys_core::yl_table_core` 使用渲染器。下列命令均从 `sys_core` 目录执行。

首次体验请看[独立示例与操作路线](demo/README.md)。接入业务数据、配置合计与单位可直接阅读[设备回退与实例配置](#设备回退与实例配置)。

## 目录分工

| 目录 | 责任 |
| --- | --- |
| `form/` | 字段定义、输入转换、校验、合计与编辑历史 |
| `interaction/` | 像素偏移、命中测试、选区、编辑值和矩形复制粘贴 |
| `render/` | 可见单元格、文字排版缓存、帧调度和 GPU 管线，着色器在 `shaders/` |
| `bindings/` | WebGPU 画布、WASM 接口和宿主数据源回调 |
| `demo/` | 独立验证页、Rust 测试数据、打包脚本和浏览器交互 |
| `fonts/` | 核心字库、内置字体及对应许可 |
| `tests/` | GPU 像素回读和打包后的 JS / WASM 事件联调测试 |
| `target/` | 本地生成的 HTML 和中间产物，不纳入版本控制 |

## 构建与验证

表格构建选用 Rust 1.100.1。只给需要图形模块的命令指定工具链，其他模块继续使用各自的默认配置。

```powershell
rustup toolchain install 1.100.1 --profile minimal --target wasm32-unknown-unknown
cargo +1.100.1 build --locked --lib --features yl_table_core
cargo +1.100.1 test --locked --lib --features yl_table_core yl_table_core
```

配有图形适配器的机器可以额外执行像素回读测试。测试覆盖中文绘制、单元格清空、相邻区域保持，以及横向、纵向、斜向、跨格和回到原点后的像素一致性。

```powershell
cargo +1.100.1 test --locked --lib --features yl_table_core yl_table_core -- --include-ignored --nocapture
```

## 独立 HTML

运行 `python src/yl_table_core/demo/build.py`，生成 `src/yl_table_core/target/yl-table.html`、`src/yl_table_core/target/yl-form.html` 和 `src/yl_table_core/target/yl-layout.html`。脚本只用 Python 标准库，调用 Cargo 和 wasm-bindgen CLI。CLI 版本须与 Cargo.lock 中的 wasm-bindgen 一致，当前为 0.2.130。可以将它放入 PATH，Windows 下也可以放在模块的 `target/wasm-bindgen.exe`。通过环境变量 `YL_TABLE_TOOLCHAIN` 可以为该脚本临时指定其他 Rust 工具链。

直接打开页面即可。优先 WebGPU，无法取得设备时切换到 Worker 中的 Canvas 2D 备用路径。需要优先使用 WebGPU 时建议通过 localhost 或 HTTPS 提供页面。点击单元格后检查上帧更新格数，停止连续更新后观察空闲保帧次数。空闲时无需重新提交 GPU 命令，输入或数据变化可打断等待。移动策略最多 120 FPS，桌面策略默认不限帧，实际呈现仍由宿主调度。

## 设备回退与实例配置

原生端可调用 `request_table_device(&instance, surface)` 获取适配器、设备和队列。常规申请失败后尝试 wgpu 软件适配器，能否使用由平台和驱动决定。若没有可用的 wgpu 设备，`Grid.cpu_frame(progress)` 可输出可见图元，宿主需提供绘制目标。Web 端可通过 `?backend=cpu` 或配置 `backend: 'cpu'` 强制验证备用路径。该路径仍需 Worker、OffscreenCanvas 和 2D 上下文，浏览器最终决定底层加速方式。系统字体、换行和控件细节可能与 glyphon / WGSL 有差异。

在示例模块启动前传入业务数据。顶层数组由外部维护，表格保存内部副本。建议使用稳定且唯一的主键。数据行的 `__editable` 优先于默认 editable，列还需配置 editProps。

```js
globalThis.ylTableOptions = {
  rowKey: 'id',
  editable: true,
  columns: [
    { prop: 'id', label: '编号' },
    { prop: 'name', label: '名称', editProps: { as: 'input' } },
    { prop: 'qty', label: '数量', editProps: { as: 'input-number' } }
  ],
  data: [{ id: 1, name: '资料', qty: 12 }, { id: 2, name: '图片', qty: 8 }],
  summary: { side: 'bottom', fields: ['qty'], label: '合计' },
  zoom: { initial: 1, min: 0.5, max: 2, gestures: true },
  historyLimit: 100,
  features: {
    edit: true, validation: true, reset: true, history: true, sort: true,
    zoom: true, gestures: true, summary: true, subtables: true,
    enter: true, tab: true, escape: true, switchKey: true, clear: true,
    paste: true, mediaPaste: false, contextMenu: true,
    addRow: true, addColumn: true, merge: true, split: true
  },
  onDataChange(rows, { type, columns, layout }) {
    console.log(type, rows, columns, layout)
  }
}
```

- 初始化后通过 `globalThis.ylTable` 或 onReady 获取实例句柄。调用 setEditable(index, enabled)、validate()、reset()、undo()、redo() 和 execute(action)。数据下标从 0 开始。显示行 0 为表头，首条记录的显示行是 1。结构变化及缩放会重建网格，应通过实例重新获取 grid。直接修改底层 model 不会自动发出宿主通知。
- onDataChange 在一次同步操作结束后提供完整数据。初始化和纯滚动不触发。onReset 接收 index 和 rows，整表重置时 index 为空，同步返回 false 可由外部接管。重置恢复已有行的原始字段值，追加操作可用撤销还原。
- 合计条支持 top、bottom、left、right 和 none。上下按列，左右按行。fields 省略时汇总所有数值字段，建议明确指定以排除数值编号。只累加数值，使用浮点计算。可传 format({ index, value, text, side, external }) 控制显示。示例工具栏可以直接换边。
- Ctrl + 滚轮或双指捏合缩放，点击比例恢复 100%。手势结束后根据设备像素比和逻辑尺寸重排、重绘，保留视口锚点。默认范围 50% 到 200%。可单独关闭手势或全部缩放。
- Ctrl / ⌘ + Z 撤销，Ctrl / ⌘ + Y 或 Shift + Ctrl / ⌘ + Z 恢复。输入框编辑时保留系统文本撤销。整次粘贴、清空、排序、合并或新增操作各占一步。默认保留 100 步，historyLimit 为 0 时关闭。可通过 createRow({data,id}) 和 createColumn({columns}) 返回新增项。右键在末尾追加，合并只改变显示，拆分后原数据仍在。
- Enter 进入或确认编辑、选项、日期时间。Esc 取消编辑或收起选区，Tab 和 Shift + Tab 可跨行，Space 切换当前开关。Delete / Backspace 跳过禁用、只读、不可清空和接管格。表单粘贴先调用 Grid.check_paste，再用 FormTable.paste 校验并提交。支持 CR、LF、CRLF、带引号字段和双引号转义，单行字段内的换行及制表符转换成空格。
- 附件粘贴默认关闭。启用 mediaPaste 后实现 `onMediaPaste({ file, row, col })`，由使用方保存图片、视频或其他文件并返回单行资源标识或 URL。Base64 可保留在宿主图片库中，通过 render.images 和图像名称引用。表格不直接保存文件或 data URI，也不负责视频播放。异步结果返回时再次检查当前目标。
- 执行 `node src/yl_table_core/tests/session.mjs` 可以验证生成页面的启动、无 WebGPU 分支、合计、子表独立操作、撤销和缩放。此测试模拟浏览器与 Canvas 接口。

### 显示单位

打开 `src/yl_table_core/target/yl-layout.html`，数量列、数字编辑框及底部合计均以“件”为单位。单位只影响显示，编辑、复制、校验、排序和合计使用原值。数字 0 显示单位，空值不在正文中单独显示单位。进入编辑后保留末尾的单位提示，列宽过窄时优先保留输入和操作按钮。

```js
const options = {
  columns: [
    { prop: 'name', label: '项目' },
    { prop: 'qty', label: '数量', unit: '件', editProps: { as: 'input-number' } },
    { prop: 'weight', label: '重量', editProps: { as: 'input-number', options: { unit: 'kg' } } }
  ],
  render: {
    renderCell: ({ row, prop, record }) =>
      row && prop === 'qty' && record.packUnit ? { unit: record.packUnit } : null
  },
  summary: {
    side: 'bottom',
    fields: ['qty', 'weight'],
    units: { qty: '件', weight: 'kg' }
  }
}
```

- 正文默认取 columns 的 unit，editProps.options.unit 优先。Render 的 unit 可按表、行、列、单格覆盖，传空字符串即可取消。表头、开关和纯进度条不附加单位。单位不执行数值换算。
- 上下合计按字段取 summary.units[prop]，其次取 summary.unit，最后继承列默认单位。左右合计跨多个字段，仅使用显式指定的 summary.unit。该项可以是字符串或函数，例如 `unit: ({ side }) => side === 'right' ? '元' : undefined`。
- 内部计算和外部赋值使用同一显示规则。先调用 format 再附加单位。外部已经提供带单位文字时，可设置 `summary.unit: ''` 或对应字段的空字符串，避免重复显示。若一列混合多种单位，应由业务方统一换算后传入合计。
- Rust 端 FormTable.populate 会同步单位。单独创建的后台 Grid 可用 `grid.set_column_units(&model.units_json())` 同步列配置，`grid.cell_unit(row, col)` 读取最终单位。

### 内部合计与外部赋值

默认由 Rust 计算。若服务端提供了跨页统计，可初始化时传入 `summary.values`，也可以在请求返回后调用实例方法。上下两边共用 columns，按列的 prop 定位。左右两边共用 rows，按 rowKey 对应的业务主键定位，排序后仍跟随记录。

```js
// 初始化时指定底部外部合计，左右仍按当前数据的 qty 字段计算。
const summary = {
  side: 'bottom',
  fields: ['qty'],
  values: { columns: { qty: 1280 } }
}

// 运行时一次替换完整合计配置，主表和子表可单独赋值。
const table = globalThis.ylTable
table.setSummaryValues({
  columns: { qty: 1280, amount: '13,580.00' },
  rows: { 1: 620, 2: 660 }
})
table.child('detail')?.setSummaryValues({ columns: { qty: 20 } })
table.setSummaryValues(null) // 所有方向恢复内部求和
```

每次调用替换上一份映射。省略某个方向时该方向恢复内部计算。提供映射后，未赋值的项和 null 留空，0 正常显示，字符串保留格式。行主键应为字符串或数字，转成字符串后必须唯一。外部合计不会写回业务数据或触发 onDataChange，编辑后由使用方决定何时刷新。原生端使用 FormTable.external_totals(values, row_key, by_row) 将单个方向的 JSON 映射对齐到当前行列顺序。

## 字库接入

默认字体为 Noto Sans SC 子集（内部字族名 `YLTableDemo`），另含等宽字体 `Fira Mono`。两者由 Rust 编译进模块，网页不需要下载字体。发布时保留 [中文字体许可](fonts/OFL.txt) 和 [等宽字体许可](fonts/FiraMono-OFL.txt)。字形由 glyphon 按需栅格化并放入图集。

原生可将已有的 `glyphon::fontdb::Database` 传给 `FontLibrary::from_database(db)`。调用 `select("字族名")` 后将 `into_system()` 的结果传给 `TableRenderer::new`。若不需要外接库，直接使用 `FontLibrary::new()`。

网页宿主可在验证页模块启动前登记字族及字体文件地址。键名须与字体内部字族名一致，值可以为单个地址或多个字重文件的地址数组。只会在选择该字族时由 Worker 加载，地址须支持无凭据的跨域访问。页面默认不配置任何外部地址。

```html
<script>
  window.ylTableFontLibrary = {
    "My Sans": ["/fonts/MySans-Regular.ttf", "/fonts/MySans-Bold.ttf"]
  }
</script>
```

自定义 Worker 也可使用 `new api.FontLibrary()`，调用 `register(bytes)` 注册 TTF、OTF 或 TTC，返回字族名称列表。调用 `select(name)` 后把字库交给 `WebTable.create(canvas, false, library, columns, rows)`。之后该字库的所有权已转交给 Rust。缺失字形依靠字库中其他字体回退，未知字族或无法读取的字体会报错。

生成 HTML 后可执行 `node src/yl_table_core/tests/interaction.mjs`。测试直接加载该文件内嵌的 WASM 和输入模块，模拟滚轮、拖动、文字组合和剪贴板事件，不读取系统剪贴板。

## 后台补图与前台滚动

打包脚本使用 release 和 `yl_table_demo`，该功能会一并开启 `yl_table_core`。只开启核心时不编译示例数据。测试文字、进度、复制和绘制都使用 `demo/mod.rs` 中的 Rust 数据源。可用 `cargo +1.100.1 test --locked --lib --features yl_table_demo yl_table_core -- --include-ignored` 检查演示数据及 GPU 像素。

`render/schedule.rs` 中的 FrameQueue 决定缓存位置、滚动预测和过期帧处理，row_bands 按整行切分画面。每个分区使用一个 Worker，Rust 在各自的 WASM 实例中按需生成文字、排版并提交 WebGPU 离屏绘制。不同分区并行执行。浏览器负责 Worker 生命周期、传递输入与编辑增量，以及切换和平移画面。原生宿主自行安排线程。

默认使用位图传输（`?present=bitmap`）。Worker 在独立的 OffscreenCanvas 上绘制，通过可转移的 ImageBitmap 交付画面，宿主持有显示画布并负责呈现。该路径仍使用 WebGPU 和后台分区绘制。

可选画布直绘（`?present=direct`）。浏览器以 transferControlToOffscreen 将内容画布一次性交给后台，透明输入层仍由页面持有。每个分区的三个输出槽共用设备和图集，分别容纳正在显示、等待呈现和正在写入的画面。所有分区提交后才切换可见槽位。槽位会占用额外的画布资源。直绘不调用 transferToImageBitmap，导出时间为零并不代表浏览器合成没有成本。

可在页面的呈现选项中切换两种模式做对照。切换会重新加载页面，未保存的编辑会清空。画布转交或初始化失败时会改用后台位图传输，以页面顶部的实际状态为准。

`Grid::paint_labels` 允许固定格式的标签复用数字片段。只有确认字体与字符串的排版可在片段边界拆分时才应开启。普通 `Grid::paint` 和用户编辑值保持完整排版。

页面加载时读取 devicePixelRatio，按物理像素绘制并以整数物理像素平移。视口边缘裁剪多余部分。窗口跨显示器改变像素比后可刷新验证页重新匹配像素密度，刷新会清空临时编辑。

缓存向左右各扩展两列，上下各扩展 10 行（移动端或 `?seek=0` 时各 6 行）。滚动时先平移现有图层，按近期速度和补图往返耗时预测位置，预测视口前方余量不足一半时提前绘制。预测距离限制在缓存范围内，反向时放弃旧方向速度。添加 `?predict=0` 可关闭预测并保留分区。最多同时处理一帧，等待期间合并滚动位置，编辑和粘贴则按顺序同步。快速跳转超出缓存时，保留最近完成的采样画面，显示追赶提示并暂时关闭画布指针命中。每次绘制输出完整缓存画面，不插帧。后台完成后立即续派最新有效视口，允许丢弃尚未展示的中间图像。

默认每两个逻辑核心分配一个绘制分区，移动端最多两个，桌面端最多三个。使用 `?lanes=1` 对比单区耗时。每个分区只绘制自己的行区间，但独立持有 WASM 内存、字体、编辑状态和 WebGPU 设备。分区全部完成后统一换图，分别报告各分区的数据与网格、排版与提交、图像导出最大耗时。等帧时间统计图像到达主线程至呈现回调的平均等待。

页面需要 Worker 和 OffscreenCanvas。WebGPU 不可用时会尝试离屏 2D 上下文，两条路径都不可用才报告初始化错误。呈现 FPS 统计页面提交的图层更新次数，补图耗时统计请求到图像返回的时间，包含线程通信和调度。

运行 `node src/yl_table_core/tests/pipeline.mjs` 可回放延迟补图、快速跳转和编辑同步。测试使用真实 WASM 时钟与 Grid，模拟浏览器离屏绘制，不能用来测量手机实际帧率。

在原生 GPU 上可使用 `cargo +1.100.1 test --release --locked --lib --features yl_table_demo scroll_throughput -- --ignored --nocapture` 比较数据、网格和渲染提交耗时。计时排除 GPU 完成等待、图像导出和浏览器刷新。

## 桌面拖动与计时

原生滚动条保留浏览器的目标位置。桌面验证页通过 Rust `ScrollMotion` 按时间平滑显示坐标，默认过渡 96 ms，界面可选 64 ms、144 ms 或关闭，切换无需刷新。横纵轴各自使用 One Euro Filter，按滑块估算速度动态调整截止频率，沿同一方向拖动时限制滤波滞后。三次 Hermite 曲线衔接前一帧的速度，在过渡期限内补齐滤波偏差。反向时从上一采样点改追最新目标，迟到的显示回调直接跳过中间进度。滚动过程中 Grid 命中采用显示坐标。手机、表格指针平移和滚轮序列不启用过渡。

原生 scroll 事件不提供滑块来源标记。页面跳过滚轮事件后 180 ms 内的滚动和表格内部拖动，其余桌面滚动视作滑块候选。桌面启用滑块路径时上下各预留 10 行，移动端保持各 6 行。平滑期间按已知目标方向分配缓存余量，跳出缓存时只排版纹理内从当前视口到目标视口的范围和周围一圈单元格，缓存只登记已覆盖范围。停止后不为同一位置再补一帧。使用 `?seek=0` 可一起关闭滚动条平滑和专用跳转路径。

桌面鼠标平移时，同一轮显示回调只应用最后一次指针偏移，抬起时额外提交最终位置。桌面和移动端在最后一次操作后至少 500 ms 内保持活跃采样，新输入重新计时。画面呈现遵守平台和手动帧率上限，静止时复用缓存，不增加呈现计数。连续动画或平滑过渡结束且输入已空闲 500 ms 后，恢复每秒一次的检查。直绘模式复用最近三个输出槽中仍有效的画面，不额外分配画布。正在写入、选区不同、进度不同或编辑版本过期的槽位不能复用。

验证页中“每秒采样”统计通过限帧检查的显示回调，“位置变化”统计物理滚动坐标变化的回调，“缓存未覆盖”统计当次目标未被当前画面完整覆盖的回调。“回拖复用”是累计成功显示历史槽位的次数。呈现 FPS 包含换图和平移，不表示显示器实际扫描率。拖动间歇、同一物理像素内的指针移动以及空闲时间都会降低这个数值。

## 滚动和编辑

演示页按需生成 10,000 行 × 100 列。浏览器原生滚动容器处理滚轮、滑动与滚动条，宿主将 CSS 坐标换算为画布物理像素。Grid 以零起始的逻辑行列保存选择和编辑值，绘制时才映射到视口。Grid 和渲染器需要使用相同的单格尺寸。格内偏移改变会重绘可见区域并复用文字排版结果，静止视口中的内容更新沿用逐格重绘。

- 左键拖动框选，Shift 点击或配合方向键扩选。空格加左键、中键或拖动平移模式可沿两个方向移动视口。
- 双击、F2 或 Enter 修改当前格，直接输入替换内容。Enter 提交，Esc 取消，Tab 提交并移动。输入法选词时不触发表格提交。
- 复制以制表符分列、换行分行。粘贴从选区左上角开始，整块越界或列数不一致会拒绝写入。暂不解析带引号的多行单元格。
- 编辑内容只保存在本次页面的内存中。刷新页面或切换演示平台会清空更改。

## 自定义渲染与点击事件

打开 `src/yl_table_core/target/yl-layout.html`，工具栏的「表背景」可以切换斑马纹、纯色、渐变和图片。第 1 行编号带图片和独立点击回调，名称列有文件夹图标，优先级列根据原始值绘制标签。点击单元格时工具栏下方显示事件顺序。外部传入 render 时使用业务配置。

```js
globalThis.ylTableOptions = {
  render: {
    images: {
      folder: '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><path fill="#e5a334" d="M2 5H10L13 8H22V20H2Z"/></svg>',
      cover: '/media/cover.png'
    },
    background: ({ width }) => width > 800
      ? { from: '#ffffff', to: '#e1f3ff', angle: 20 }
      : '#ffffff',
    rowStyle: ({ row, record }) => {
      if (!row) return { background: '#e9eff8' }
      if (record?.enabled === false) return { color: '#64748b' }
    },
    columnStyle: ({ prop }) => prop === 'qty' ? { color: '#0369a1' } : undefined,
    rows: { 1: { background: { from: '#dcfce7', to: '#f0fdf4' } } },
    columns: { 0: { color: '#475569' } },
    cells: {
      '1,0': { image: 'cover', size: 28, onClick: ({ record }) => {
        console.log(record)
        return false
      }}
    },
    renderColumn: ({ row, prop }) => row && prop === 'name' ? { icon: 'folder' } : undefined,
    renderCell: ({ row, prop, value }) => {
      if (row && prop === 'priority' && value === 2) {
        return { text: '紧急', tag: '#fee2e2', color: '#b91c1c' }
      }
    },
    onCellClick: ({ row, col, value }) => console.log(row, col, value),
    onColumnClick: ({ prop }) => console.log(prop),
    onRowClick: ({ record }) => console.log(record),
    onBackgroundClick: ({ event }) => console.log(event.clientX, event.clientY)
  }
}
```

- 行列坐标从 0 开始，第 0 行为叶子表头。静态样式逐属性按 tableStyle、rowStyle、columnStyle、单元格顺序覆盖。rows、columns 和 cells 支持固定位置的对象或回调。renderRow、renderColumn、cellStyle、renderCell 依次在单元格上下文中执行，再应用 cells 中的特例。可用 row、col、record、prop、label、value、text、rows、cols。无表单的示例没有 record。回调要同步返回可绘制配置。
- background 可为 #RRGGBB 或 `{from,to,angle,image}`。angle 按度计算，0 从左到右，90 从上到下。背景图按作用范围铺满，透明区域透出底色或渐变。选区、焦点、错误标记由表格绘制。表头分组独立绘制。图片与图标共享具名图片库，支持 SVG 字符串、data URL 或允许跨域读取的地址。imageSize 指定纹理层边长，默认 256，最大 1024，每个实例最多 64 层。初始化时解码一次，修改图片库需重新初始化。
- 单格可组合一个前景 image 或 icon、文本、单行圆角 tag 及背景。size 指定前景图的逻辑像素尺寸，前景图保持原始宽高比。text 只替换显示文字及悬停详情，编辑和复制仍读原文。开关保留原有独立控件。样式中的 onClick 仅保留在宿主，不序列化到 GPU。
- 短按按单元格、列、行、背景、整表顺序分发，具体样式的 onClick 先于同级通用事件。背景对象也可提供 onClick，采用最近的回调。参数额外包含 event、timeStamp。同步返回 false 可以阻止后续回调和默认编辑、排序或切换。空白区域仅调用背景事件。拖动选区、调节尺寸、平移和取消操作不触发单击。
- 样式按可见窗口缓存，编辑会使当前行失效。外部状态改变后调用 `globalThis.refreshTableRender()` 重新计算可见样式。原生端调用 `Grid.set_render(json, replace)`，结构为 table、rows、columns 和 cells，cells 使用 [行,列,样式] 数组。replace 为 false 时只更新传入的位置。原生 image 字段从 1 开始对应 `TableRenderer.set_render_images` 注册的 RGBA 图层，0 表示无图。
- 重新生成页面后运行 `node src/yl_table_core/tests/render.mjs` 验证渲染配置、位置复用和点击行为。

### 常用 Render 和子表

打开 `src/yl_table_core/target/yl-layout.html`。首行下方显示文件明细，第二行任务名称格里显示分类统计。左侧 40 个逻辑像素的固定栏显示右向或下向箭头。点击箭头切换整行子表，工具栏可单独切换这两个示例。第四行演示只读接管，编号列演示链接，第四行的任务名称格演示按钮。

在初始化前配置 `globalThis.ylTableOptions`。普通样式保留原控件，`takeover: true` 停用默认表单编辑。指定 `type` 默认开启接管，可通过 `takeover: false` 关闭。可用类型包括 text、link、button、tag、status、icon、image、progress。进度值使用 0 到 1 的数字。图片和图标复用父表的 images 注册表。

```js
globalThis.ylTableOptions = {
  render: {
    rows: { 4: { takeover: true, background: '#eff6ff' } },
    renderColumn: ({ row, col }) => row && col === 0 ? { type: 'link' } : null,
    cells: {
      '4,1': { type: 'button', text: '详情', onClick: ({record}) => {
        console.log(record)
        return false
      } }
    }
  },
  subtables: [
    {
      id: 'files', parentKey: 1, expanded: true,
      columns: [
        { prop: 'name', label: '文件', weight: 2 },
        { prop: 'percent', label: '进度' }
      ],
      data: ({record}) => [{ name: record.name, percent: 72 }],
      render: {
        renderColumn: ({row, prop, value}) => row && prop === 'percent'
          ? { type: 'progress', value: value / 100 } : null,
        onCellClick: ({parent, record}) => console.log(parent.id, record)
      }
    },
    {
      id: 'summary', row: 2, col: 1, rowHeight: 30,
      columns: [{ prop: 'count', label: '文件数' }],
      data: [{ count: 12 }],
      render: { cells: { '1,0': { type: 'tag' } } }
    }
  ],
  onExpandChange: (keys, change) => console.log(keys, change.ids, change.expanded)
}
```

- 子表 id 唯一，默认收起。row 从 1 开始，表示父表数据行位置。使用 parentKey 时按业务主键定位，排序后跟随记录，键字段由 rowKey 指定，默认 id。省略 col 时铺满视口并将后续行下移，指定从 0 开始的 col 时嵌入该格并撑高所在行。展开栏不占用业务列号。
- 列宽按正整数 weight 分配，默认 1。默认子表行高 32，首行为标题。设置 header 为 false 后第 0 行即首条记录。子表 render 使用相同的样式与点击接口，parent 包含 id、row、col 和父记录 record。点击子表不触发父表点击事件。
- 调用 `toggleSubtable(id, expanded)` 控制单个子表，省略第二个参数时切换。批量调用 `expandAllSubtables()` 或 `collapseAllSubtables()`。同一父行的多个子表共享一个箭头，有任意展开项时点击会全部收起。外部数据变化后调用 `refreshTableRender()`。
- 原生端通过 `Grid.set_layout` 传入 expandRows 行号到展开状态的映射，并在 subtables 数组中只传已展开项。每项含 row、可选 col、weights、二维字符串数组 data、可选 rowHeight 和原生 render 计划。先用 expansion_hit 检测固定栏，再用 subtable_hit 读取展开项下标及子表行列。hover_expansion 接收悬停行号，传 0 清除。
- Web 端带表头的子表默认复用主表挂载函数。配置 columns、data、editProps、features、summary、zoom、render 和 onDataChange 等参数，使用 child(id) 获取可见实例。子表的 onDataChange 会收到子表完整行数据，父表可通过 onSubtableChange 获取 parent 信息和此次子表变化。各实例具有独立的选区、校验、滚动和历史。父表记录不会自动嵌入子表修改，持久化由使用方决定。子表 height 默认为内容高度，上限 360 个逻辑像素，可单独指定。
- 每个可见交互子表使用独立的画布与工作线程。完全离屏或收起后释放其绘制实例，保留模型及历史。需要大量只读明细时可设 mirror 为 false。header 为 false 也采用轻量展示路径，复用父表的图元和点击回调，不提供独立编辑。格内子表不能占用合并格，行下展开不能切开纵向合并区域。单个父行连同展开区最多 16384 物理像素。

## 交互式排版、详情气泡与列排序

在 `src/yl_table_core/target/yl-layout.html` 选中任意单元格，工具栏可切换作用范围、水平对齐、垂直对齐和长文字显示方式。「恢复继承」清除当前范围的三项显式设置。第 5 行名称由行键回调开启换行。将文字所在行拖高可以容纳更多行。排版不写入换行符，不改变原文、复制值或手动行高。格内编辑仍为单行输入。带入原值时光标在末尾，进入编辑后单击定位，双击按标点、符号和空白选择连续文本，整行无分隔符时选中整行，三击全选。未编辑时直接键入仍会覆盖原值。

```js
globalThis.ylTableOptions = {
  layout: {
    wrap: false,
    columnAlignments: { 1: { wrap: true, align: 'left' } },
    cellWrap({ row, col, prop, record, value, text, wrap }) {
      if (!row || prop !== 'name') return undefined
      if (record.priority === 2) return true
      if (text.length < 8) return false
      return undefined
    }
  },
  detail: { enabled: true, delay: 320, maxWidth: 360, maxHeight: 240 },
  rowKey: 'id',
  sortable: ['name', 'qty', 'date'],
  async onSort({ col, prop, label, order, rows }) {
    const compare = new Intl.Collator('zh-CN', { numeric: true })
    const read = row => prop.split('.').reduce((v, key) => v?.[key], row)
    rows.sort((a, b) => (order === 'asc' ? 1 : -1) * compare.compare(read(a), read(b)))
    return { rows }
  }
}
```

- 换行依次采用单元格显式设置、cellWrap 回调、列设置、全表设置。显式设置写在 cellAlignments 的 wrap 字段。动态回调同步返回 true 或 false，返回 undefined 或 null 则继承。row 从 0 开始，表头占第 0 行，col 为逻辑列号。record 是当前表单行快照，value 为字段原值，text 为显示值，wrap 为列或表的继承值。表头及无表单的数据源没有 record。回调按可见格延迟计算，编辑后重新计算相关行，排序、粘贴及布局变更后按需更新。Rust 宿主可用 Grid.wrap_targets、set_cell_wrap 和 cell_wrap。
- 使用实际字形宽度计算省略号和断行。多行仍放不下时最后一行保留省略号。单元格连省略号都放不下时仍可悬停查看详情。详情使用纯文本，自动避开目标格与当前焦点格，空间不足时缩小并内部滚动。可额外设置 detail.width 和 detail.height 指定期望尺寸，单位均为 CSS 像素。没有可用区域时不显示。工具栏可直接改最大宽高。
- 在表单示例点击叶子列标题交替升降序，或在工具栏点升序、降序。sortable 可设置为字段名数组或 false，默认所有叶子列可排序。onSort 可返回行数组、包含 rows 的对象或对应的 Promise。外部可按需请求服务端。未配置时调用 Rust 的 sort_column，按原值稳定排序，空值置后，文本按字符串顺序排列。跨行选区在排序后收拢到原活动记录，避免选中无关行。外部排序要求原有行键集合和数据列结构保持不变，rowKey 对应唯一的顶层字符串或数字字段。新结果按行键保留还原值和禁用状态，晚到的旧请求或与新编辑冲突的结果不会覆盖表格。
- 重新生成页面后可运行 `node src/yl_table_core/tests/tools.mjs` 验证工具栏、回调、异步排序与气泡位置。

## 布局、吸附与合并

打开 `src/yl_table_core/target/yl-layout.html`，或在表单示例中点击「布局与子表」。此页固定首列和三级表头，数字框使用外部 SVG 三角。第 3 至 4 行的编号固定合并，第 6 至 9 行的编号按「处理方式」动态分组。修改第 8 行的处理方式即可观察拆分。三个独立页面之间切换会丢弃临时编辑。

Web 宿主在页面模块启动前传入布局。数值采用 CSS 像素，表格宽高也可用 CSS 长度。下标按 Grid 从 0 开始，示例第 0 行是表头，第 1 行对应第 1 条数据。

```js
globalThis.ylTableOptions = {
  validation: { color: '#dc2626', autoJump: true, continuous: true },
  layout: {
    width: '100%', height: 520,
    columnWidth: 200, rowHeight: 40,
    align: 'left', verticalAlign: 'middle',
    columnAlignments: {
      0: { align: 'center' },
      2: { align: 'right' }
    },
    cellAlignments: [
      { row: 3, col: 2, verticalAlign: 'top' },
      { row: 5, col: 1, align: 'center', verticalAlign: 'bottom' }
    ],
    columnWidths: { 0: 90, 1: 240, 10: 130 },
    rowHeights: { 0: 46, 3: 60 },
    headerGroups: [
      { label: '任务信息', col: 1, cols: 3 },
      { label: '计划安排', col: 4, cols: 4 },
      { label: '日期区间', level: 1, col: 4, cols: 2 },
      { label: '执行状态', level: 1, col: 6, cols: 2 }
    ],
    headerHeights: { 0: 32, 1: 32, 2: 38 },
    starColor: '#dc2626', focusColor: '#2563eb',
    border: true, borderColor: '#dee5ef', borderWidth: 1,
    padding: 9, cellGap: 0, cellRadius: 0, gap: 3, radius: 4,
    stickyHeader: true, fixedLeft: [0], fixedRight: [10],
    upSvg: '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M2 11 8 4 14 11Z"/></svg>',
    downSvg: '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M2 5 8 12 14 5Z"/></svg>',
    merges: [
      { row: 3, col: 0, rows: 2 },
      { row: 6, col: 0, rows: 20, groupBy: [10], when: { column: 6, equals: '开' } },
      { row: 31, col: 1, rows: 2, cols: 2 }
    ]
  }
}
```

- headerGroups 用 col 和 cols 指定起始列和连续列数。level 从 0 开始，子组必须完全落在同一个父组内，同级不可重叠，分组不能跨固定区。叶标题来自原列名，自动占满剩余层级。headerHeights 按层覆盖高度，未指定的层使用 rowHeights[0] 或默认行高。所有层共用逻辑第 0 行。只需横向合并叶标题时，可在 merges 中配置 `{row:0,col:1,cols:2}`，保留左侧标题，不可跨组或跨入数据区。
- 鼠标拖动任一级表头的右边界只改变该边界左侧的一列。右固定区使用左边界。父级宽度始终为子列宽度之和，其他列不分摊变化量。拖动行或表头层下边界单独调整高度。拖动中取消指针捕获会恢复原尺寸。示例保留原生触摸滚动，鼠标调宽、调高的默认下限为 48 和 24 CSS 像素，初值更小时允许保留初值。容器溢出后沿对应轴原生滚动。尺寸调整仅在本次页面有效。
- 宿主用 `Grid.resize_target(x,y,margin)` 查询设备像素位置的调节目标，返回类型、下标、当前尺寸、方向，类型 1、2、3 分别对应 columnWidths、rowHeights、headerHeights。未命中时返回空数组。`header_box(level,col)` 返回该列所属分组的矩形和裁剪边界，无分组时返回空数组。调节时将更新后的布局同步给渲染线程，并用 `FrameQueue.resize_content` 更新内容范围。
- 默认不固定、不合并。默认表单列宽 254，滚动示例列宽 165，行高 40。单独指定的宽高优先。padding 控制内容左右留白，cellGap 和 cellRadius 控制静态格子，gap 和 radius 控制聚焦及错误内框。间距按单侧计算。单格聚焦不加蒙层，多格框选保留淡蓝色反馈。
- 水平方向 align 取 left、center、right，垂直方向 verticalAlign 取 top、middle、bottom。两个方向分别按单元格、列、全表顺序查找。上述第 3 行第 2 列继承列的右对齐，单独靠上。合并区域使用左上角的逻辑坐标。未配置时文字靠左，开关居中，垂直方向居中。分组标题独立居中，叶标题可用第 0 行的配置。编辑框沿用单元格对齐，步进按钮、下拉、日历和清空图标保留在尾部。Grid.cell_alignment(row,col) 返回水平、垂直两个方向的索引，每个方向的三个位置依次对应 0、1、2。
- 图标尺寸取初始化的基准行高，调节单行或单列时保持比例。上下箭头可分别传入 SVG。浏览器在配置时提取 32×32 的 8 位透明度，GPU 按实际尺寸过滤，颜色跟随控件状态。原生端可直接配置 arrowAlpha，两个数组各按行优先存放 1024 个透明度值，空数组使用内置图标。仍兼容旧版 arrowMasks 的 16×16 位图，每个图标用 8 个 u32，低位在前。
- fixedLeft 和 fixedRight 按数组顺序排列固定列，数据索引不变。固定区占满视口时暂时取消该方向的吸附。吸附方向使用精确视口原点，另一方向仍可预绘。表头吸顶时由一个绘制分区处理，避免多个分区各画一次表头。
- rows、cols 是跨度，省略时为 1。合并只改变显示，保留被覆盖的原始数据。显示与点击使用左上角主格，方向键跳过被覆盖部分。合并范围不能重叠、越界或跨越吸附分区。校验错误会临时拆开相关区域，修正后恢复。
- when 比较指定列的显示字符串，groupBy 按一列或多列连续相同的非空显示值分组。两者并用时，先筛选条件再在连续行内分组。条件值来自 Grid 已装载的字段，编辑后重新计算。程序化数据源需用 edit 装载条件列。矩形复制粘贴仍按底层逻辑行列操作。
- Rust 调用 `Grid.set_layout(json, scale)` 初始化布局。构造 Grid 的宽高参数仍是基准格的设备像素。调用 `scroll_to` 提供视口尺寸，`origin` 返回滚动位置，`extent` 返回内容尺寸，`cell_box` 返回单元格 x、y、宽、高及分区裁剪左、上、右、下边界。渲染线程和输入线程应使用相同的配置和缩放比例。
- 构建后可用 `node src/yl_table_core/tests/layout.mjs` 检查缩放、合并命中和吸附轴的缓存原点。

## 指针配置

每个 Grid 独立保存指针配置。Web 宿主调用 `attachInput` 时可传入 `cursors`，值使用有效的 CSS cursor 样式。独立示例也可在模块启动前设置 `globalThis.ylTableOptions = { cursors: { switch: 'help' } }`。

```js
const controls = attachInput({
  ...options,
  cursors: { switch: 'help', timeWheel: 'ns-resize' }
})
// 每次调用替换整份覆盖项，此处只让普通格和框选使用系统十字。
controls.setCursors({ cell: 'crosshair', selecting: 'crosshair' })
controls.setCursors({}) // 恢复全部默认值
```

| 区域 | 配置键 | 默认值 |
| --- | --- | --- |
| 普通格、框选、表头、表格外空白、浮层背景 | cell、selecting、header、outside、panel | default |
| 未编辑的文本框、数字框 | input、number | 继承 cell |
| 编辑器 | editor | text |
| 调列宽、调行高 | columnResize、rowResize | col-resize、row-resize |
| 清空、数字步进、开关、下拉框、日期框 | clear、step、switch、select、date | pointer |
| 下拉选项、日期、日历导航、日期快捷项、浮层按钮 | option、day、calendarNav、shortcut、panelButton | pointer |
| 禁用项 | disabled | not-allowed |
| 平移待命、时间滚轮、下拉滚动条 | pan、timeWheel、scrollbar | grab |
| 平移、时间滚轮、列表、滚动条拖动中 | panning、timeDrag、listDrag、scrollbarDrag | grabbing |

自定义宿主通过 `Grid.set_cursors` 传入 JSON 对象字符串。表单和浮层分别用 `cell_cursor_role`、`panel_cursor_role` 获取命中区域，再调用 `Grid.cursor_style` 读取当前实例的样式。旧接口 `cell_cursor`、`panel_cursor` 仅返回内置默认样式。

## 升级依赖

- `glyphon 0.12` 使用 `wgpu 30` 和 `cosmic-text 0.19`。文字与背景管线共享设备和渲染通道，升级后通过 `cargo +1.100.1 tree --locked --features yl_table_core -i wgpu` 检查两条依赖路径。
- Windows 下检查 `gpu-allocator` 和 `wgpu-hal` 是否解析到相同主次版本的 `windows`，否则 DirectX 12 类型无法互传。`sysinfo` 可以继续使用它自身的版本。

运行 `node src/yl_table_core/tests/pauses.mjs` 可回放带有 32、46、63、78 ms 间隔的滑块输入。`misses` 是采样时上一张缓存未覆盖视口的次数，`meanDeltaChange` 是相邻采样位移差绝对值之和除以移动次数。测试使用模拟后台耗时，不测量设备实际帧率。

## 表单编辑

打开 `src/yl_table_core/target/yl-form.html` 或在滚动验证页点击「表单示例」。两个示例独立初始化，切换会清除未保存的编辑。单击或 F2 编辑。数字框右侧的上下箭头按 options.step 调整（默认 1，示例 0.5）。数字框只为箭头预留空间，选中数字格后按 Delete 可清空允许清空的字段。可清空的文本框有值时在悬停或聚焦时显示细线 SVG 清空叉。下拉箭头原位切换为清空叉，日期框仅在指针停在日历图标上时切换。必填项清空后需补填才能通过校验。单击 Switch 直接切换，保留原选区和键盘焦点。由开关开始拖动超过阈值后进入框选，不切换开关。单击日期框或下拉框即可展开浮层和输入。搜索按选项名称过滤，回车优先采用精确匹配，Esc 取消。日期可连续输入 20261214，日期时间可输入 20261214093000，范围可连续输入两组日期。第 2 行默认只读，第 3 行的数量禁用。点击「校验全表」会先定位到第 50 行的空数量，输入合法数字并按 Enter 后继续定位到第 100 行的空名称。

Rust 的 `form/` 子模块随 `yl_table_core` 编译。控件值转换分布在 `input.rs`、`number.rs`、`select.rs`、`date.rs`、`range.rs`、`switch.rs`，共用 `schema.rs` 的列定义和 `validation.rs` 的校验逻辑。只有样例数据生成依赖 `yl_table_demo`。

```js
const columns = [
  {prop:'name', label:'名称', editProps:{as:'input', required:true}},
  {prop:'qty', label:'数量', editProps:{as:'input-number', options:{min:0, precision:2}}},
  {prop:'level', label:'优先级', editProps:{as:'select',
    options:{options:[{label:'普通',value:1},{label:'紧急',value:2}]}}},
  {prop:'period', label:'工期', editProps:{as:'date', options:{type:'daterange'}}},
  {prop:'enabled', label:'启用', editProps:{as:'switch'}}
]
const rows = [{__editable:true, name:'任务', qty:0, level:1, period:null, enabled:false}]
const form = new api.FormTable(JSON.stringify(columns), JSON.stringify(rows))
const grid = new api.Grid(form.row_count()+1, form.column_count(), 224, 40)
form.populate(grid)
const label = form.edit(0, 2, '紧急')
grid.edit(1, 2, label)
grid.set_control(1, 2, form.control(0, 2))
const errors = JSON.parse(form.validate_detail())
const data = JSON.parse(form.data_json())
```

- 行、列索引从 0 开始。示例把 Grid 第 0 行留给表头，数据行 i 映射到 Grid 的 i+1 行。表单是业务值来源，Grid 保存显示文本，修改成功后同步给显示网格和 Worker。绕开表单直接写 Grid 不会自动修改业务数据。
- `populate` 适合一次装载中小规模表单，会生成整表显示文本。模型保留原始行副本供还原。大型数据源可用 `text(index,col)` 按需读取显示值。百万格滚动示例仍采用原来的稀疏编辑机制。
- `set_editable` 控制行，`set_disabled` 控制单元格。无 editProps 的列只读。用 `reset_row` 还原原始行数据及其编辑标记。日期支持 year、month、date、datetime 及对应 range 类型。范围值为两个日期字符串的数组，粘贴时用 ~ 分隔。
- `validate_detail()` 检查所有可编辑行，传入行号时仅检查该行。每个错误字段返回首条错误及 index、col、prop、label、message。规则依次取列 rules、editProps.rules 和自动必填，支持 required、min、max、len、type、message。trigger 仅作为配置保留，实际校验发生在写入或主动检查时。
- `preview` 返回类型转换后的 JSON 字符串且不落盘，可供宿主执行自定义校验和异步保存。宿主负责处理事件工厂、动态禁用条件和异步结果的时序。成功后再调用 `edit`。矩形粘贴直接走 `paste` 的内置校验，返回 JSON 格式的 [行, 列, 显示文本] 列表。它不会调用宿主异步钩子。
- 在 `sys_core` 目录运行 `node src/yl_table_core/tests/form.mjs`，使用打包后的 WASM 和模拟 DOM 检查表单操作。

### 错误标记、消息接管和连续定位

普通行使用白底和浅灰斑马纹，表头必填星号默认红色。调用 `attachForm` 时传入 `validation`，也可在独立示例启动前配置 `globalThis.ylTableOptions.validation`。运行时用 `form.setValidation({ continuous: false })` 更新部分设置。

```js
const validation = {
  color: '#dc2626',
  autoJump: true,
  continuous: true,
  onError({ source, first, errors, message }) {
    // 可用业务系统的消息框显示 message，或根据 errors 构造错误列表。
    console.log(source, first.index, first.prop, errors.length)
    return false // 保留内置提示。宿主已经展示时省略这一行。
  }
}
```

- `form.validate()` 会先尝试提交正在编辑的草稿。草稿非法时停在编辑格并报告原因。成功后按数据行、列顺序检查所有可编辑行，返回错误数组，同时标出全部失败单元格。
- `color` 使用六位十六进制颜色，默认红色。错误使用圆角内框，保留正常文字和行背景。修改颜色时更新已有标记，必填星号由布局单独配置。
- 默认自动定位第一处错误。成功提交后只复查改动字段，删除已解决的标记并定位下一处，末尾还有遗漏时从头继续。批量粘贴只定位一次。草稿输入、取消和失败提交不推进。
- `continuous: false` 只关闭后续定位，仍会清除已解决的标记。`autoJump: false` 同时关闭首次和后续定位，不改变校验时的选区与滚动位置。
- `onError` 的 source 可为 validate、recheck、edit 或 paste。first 是当前提示的字段，index、col 从 0 开始，prop、label 和 message 提供业务上下文。errors 包含本次错误详情。未提供回调、返回 false、抛出异常或 Promise 拒绝时使用内置提示。接管提示不影响标记与定位。
- 原生宿主可通过 `FormTable.start_review()` 建立校验状态，写入后调用 `take_review()` 取出增量和下一项，再用 `Grid.set_error` 设置或清除标记。示例为 Grid 表头预留第 0 行，数据行号需要加一。`validate_detail()` 仍为只读查询。

### 下拉多选和字段事件

独立示例中「任务标签」绑定 `extra.tags`，「处理方式」绑定 `extra.mode`。前者支持多选和新建，后者关闭搜索和清空按钮。字段名按点分路径读写对象，缺失的父对象在第一次成功写入时创建。已有行直接使用带点的完整键名时，优先读写原键。父列和子列不能同时绑定。

```js
const column = {
  prop: 'extra.tags', label: '任务标签',
  editProps: {
    as: 'select',
    options: {
      multiple: true, maxCount: 3, filterable: true,
      allowCreate: true, clearable: true,
      options: [{ label: '审核', value: 1 }, '回访', '通知']
    }
  }
}
```

- 多选保留勾选顺序和选项类型。选择「审核」「回访」后，显示为 `审核、回访`，保存为 `[1,"回访"]`。剪贴板用顿号分隔，标签内的顿号与反斜杠用反斜杠转义。
- 搜索与滚动保留已选项。输入后点击「添加当前输入」加入自建项。确定、Enter 或 Tab 提交全部勾选项，取消、Esc 或点击外部放弃草稿。自建值随该行保存，不会自动追加到其他行的候选列表。
- `maxCount` 限制可选数量，省略或为 0 时不限。多选清空保存空数组。必填标记显示在表头，显式清空必填项后仍需通过整表校验。
- `filterable: false` 关闭下拉搜索，`clearable: false` 关闭清空按钮和 `clear_input`。两者默认开启。只读使用 `disabled`。文本框支持 `maxlength` 或 `maxLength`，按 Unicode 标量计数，输入法组字结束后限长。超长的整格粘贴会拒绝整批写入。

列配置使用 JSON 传入 Rust。将函数单独放在 `attachForm` 的 `events` 参数中，按字段名注册。独立示例读取 `globalThis.ylTableOptions.events`。

```js
const events = {
  'extra.tags': ({ index, row }) => ({
    'on-open-change': open => console.log(index, open),
    'on-create': value => console.log(row.id, value),
    'on-change': (value, { previous }) => console.log(previous, value)
  })
}
```

事件处理器也可以直接传对象。行号从 0 开始，row 是快照。变更事件只在成功提交且值发生变化时派发。回调是提交通知，不负责阻止写入或失败回滚。自定义宿主用 `watch_field(col, true)` 订阅，再用 `take_change(index, col)` 消费。同一格在消费前多次变更时，保留最初的旧值和最后的结果。

### 表单控件绘制与命中

- `form/controls.rs` 提供控件标识、命中、数字步进和开关切换。`Grid.set_control` 与文本同步到各个绘制分区，背景着色器在同一次绘制中完成按钮、开关和图标。控件标识的高位表示禁用。开关仍能复制为文本。
- `form/panel.rs` 管理选择列表、日期时间面板、命中和提交，`form/calendar.rs` 管理日历计算。单日期使用单月面板，点选即提交。日期范围显示相邻两个月，连续选两天或使用快捷区间提交。三天和七天包括今天，本周按周一至周日计算，本月为完整自然月，三月、半年和一年为截至今天的滚动区间。日期时间面板选定日期后自动进入时分秒滚轮，也可用「选择时间」「选择日期」来回切换。点击目标数字、滚动鼠标或上下拖动单列均可选择时间，松手后吸附到中央，点击「确定」才写入。时间列独立循环，不会改变日期或给其他列进位。滚轮状态和动画在 `form/panel/time.rs` 中实现。
- `form/panel/layout.rs` 生成可见布局，`form/panel/paint.rs` 负责 Web 绘制。示例「分组」列有 5000 个选项，Rust 共享原始选项，虚拟窗口显示七行，非整行偏移时最多构造八个可见项。滚轮、触摸拖动和滚动条拖动共用像素偏移。
- `FormPanel.place` 使用单元格在当前视口中的坐标，依次检查下、上、右、左。无完整空间时选剩余空间较大的一侧并限制在视口内。单元格离开视口时关闭面板。
- 原生端可读取 `FormPanel.buttons()` 的布局和状态。Web 端由 Rust 调用 Canvas 2D 绘制浮层。宿主提供画布、视口坐标和原生文本输入法，转发事件及同步编辑增量。浮层移动时只更新位置，无需重画日历。

### 控件动画

`form/motion.rs` 按单调时钟采样浮层和开关过渡。浮层从靠近当前格的一侧展开，展开约 160 ms，收起约 120 ms，开始收起时立即停止命中。Switch 点击后立即更新业务值，滑块和轨道颜色在约 180 ms 内变化。短时间反向操作从当前进度继续。宿主启用减少动态效果时直接显示最终状态。
